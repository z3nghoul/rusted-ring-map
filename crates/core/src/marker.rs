use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::{
    Character, Error, Place, Quests, RENEWABLE_CATEGORIES, Result, fog::Piece, world::Origins,
};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    #[default]
    Surface,
    Underground,
    Dlc,
}

impl Layer {
    /// Its tile folder inside `data/tiles`.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Surface => "surface",
            Self::Underground => "underground",
            Self::Dlc => "dlc",
        }
    }
}

/// The game's player markers you can pick for your own: `map/memo_<n>`.
pub const STAMPS: std::ops::RangeInclusive<u32> = 20..=29;

/// File extension of tiles and icons in `data`.
pub const PICTURE_FILES: &str = "webp";

/// The player character's icon on the map.
pub const PLAYER: &str = "map/Player_02";

/// Text in several languages: language code -> text.
pub type Names = BTreeMap<String, String>;

/// Text in the requested language, else English, else any.
pub fn localized<'a>(names: &'a Names, language: &str) -> &'a str {
    names
        .get(language)
        .or_else(|| names.get("en"))
        .or_else(|| names.values().next())
        .map_or("", String::as_str)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub name: Names,
    pub count: u32,
    /// Game image, like `Marker::picture`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The item's own category: a marker holding a set has one for all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// The event after which a marker is gone from the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Until {
    pub flag: u32,
    /// "until the Erdtree burns".
    pub text: Names,
    /// The character doesn't disappear, they move elsewhere.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moves: bool,
}

/// Icon and colour the user picked for their own marker. Unset means the default for user markers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// A plain shape `shape:<n>` or a player marker from the game, `map/memo_<n>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// `0xRRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    /// Stable: `grace:<id>`, `lot:<id>:<map>:<object>`, or `custom:<hex>` for the user's own.
    pub id: String,
    /// Main category, an id from `reference/categories.toml`.
    pub category: String,
    /// Extra ones: for an enemy or boss, its one-time drop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    pub name: Names,
    pub layer: Layer,
    /// Layer coordinates: x, height, z.
    pub pos: [f64; 3],
    /// Game map `mAA_BB_CC_DD`. Only needed while extracting, not written to the file.
    #[serde(skip)]
    pub map: String,
    #[serde(default)]
    pub flag: Option<u32>,
    #[serde(default)]
    pub items: Vec<Item>,
    /// Key in `MarkerData::regions`.
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub note: Names,
    /// Ids of linked markers: what a puzzle needs and
    /// what it gives. Written on one side, shown on both.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// Only for missable things.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Until>,
    /// Image in `data/icons`: `item/<iconId>` or `map/<name>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Only for the user's own markers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// Only for character locations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    /// Sets of map pieces, any of which uncovers this spot. Empty: it's never covered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fog: Vec<u32>,
}

impl Marker {
    /// All categories without duplicates, the main one first.
    pub fn categories(&self) -> impl Iterator<Item = &str> {
        let also = self.also.iter().filter(|c| **c != self.category);
        std::iter::once(&self.category)
            .chain(also)
            .map(String::as_str)
    }

    /// Respawns, so it can't be marked found.
    pub fn renewable(&self) -> bool {
        RENEWABLE_CATEGORIES.contains(&self.category.as_str())
    }

    /// A find that counts towards progress. Plants and characters don't.
    pub fn counted(&self) -> bool {
        !self.renewable() && self.place.is_none()
    }
}

/// The game sets it itself if the player owns the Tarnished Edition.
pub const EDITION_FLAG: u32 = 6953;

/// Something ordinary enemies drop at random. It has no spot on the map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RandomDrop {
    pub item: Item,
    /// Who drops it, the most numerous first.
    pub from: Vec<Dropper>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dropper {
    /// Empty when neither the game nor `reference/enemies.toml` names this kind.
    pub name: Names,
    /// Regions where it stands.
    pub regions: BTreeSet<String>,
}

/// Contents of `data/markers.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MarkerData {
    /// Names used by hints that don't appear on the map by themselves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<Names>,
    /// Region names.
    #[serde(default)]
    pub regions: BTreeMap<String, Names>,
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub characters: Vec<Character>,
    #[serde(default)]
    pub drops: Vec<RandomDrop>,
    /// Ids of markers that don't exist without the Tarnished Edition.
    #[serde(default)]
    pub edition: BTreeSet<String>,
    /// Where dungeon maps have their origin on the picture.
    #[serde(default)]
    pub origins: Origins,
    /// Parts of the map picture covered until their fragment is found.
    #[serde(default)]
    pub pieces: Vec<Piece>,
}

impl MarkerData {
    pub fn read(folder: &std::path::Path, language: &str) -> Result<Self> {
        let mut data: Self = serde_json::from_slice(&std::fs::read(folder.join("markers.json"))?)?;
        let mut packed = false;
        data.visit_names(|n| packed |= n.contains_key("#"));
        if !packed {
            return Ok(data);
        }
        let column = |lang: &str| -> Result<Vec<Option<String>>> {
            let bytes = std::fs::read(folder.join(format!("names-{lang}.json")))?;
            Ok(serde_json::from_slice(&bytes)?)
        };
        let english = column("en")?;
        let translated = if language != "en"
            && language
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            match column(language) {
                Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => vec![],
                result => result?,
            }
        } else {
            vec![]
        };
        let mut invalid = false;
        data.visit_names(|names| {
            let Some(key) = names.remove("#") else { return };
            let Some(id) = key.parse::<usize>().ok().filter(|&n| n < english.len()) else {
                invalid = true;
                return;
            };
            if let Some(name) = &english[id] {
                names.insert("en".into(), name.clone());
            }
            if let Some(Some(name)) = translated.get(id) {
                names.insert(language.into(), name.clone());
            }
        });
        if invalid {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "markers.json / names-en.json",
            )
            .into());
        }
        Ok(data)
    }

    /// Every field that needs the dictionary when the map is prepared and opened.
    pub fn visit_names(&mut self, mut visit: impl FnMut(&mut Names)) {
        for term in &mut self.terms {
            visit(term);
        }
        for region in self.regions.values_mut() {
            visit(region);
        }
        for m in &mut self.markers {
            visit(&mut m.name);
            visit(&mut m.note);
            if let Some(until) = &mut m.until {
                visit(&mut until.text);
            }
            for item in &mut m.items {
                visit(&mut item.name);
            }
        }
        for c in &mut self.characters {
            visit(&mut c.name);
            if let Some(bell) = &mut c.bell {
                visit(&mut bell.name);
            }
            for goods in &mut c.shop {
                visit(&mut goods.item.name);
                if let Some(ash) = &mut goods.ash {
                    visit(&mut ash.name);
                }
                visit(&mut goods.currency);
                match &mut goods.after {
                    Some(crate::After::Give(item)) => visit(&mut item.name),
                    Some(crate::After::Note(note)) => visit(note),
                    _ => {}
                }
            }
        }
        for drop in &mut self.drops {
            visit(&mut drop.item.name);
            for enemy in &mut drop.from {
                visit(&mut enemy.name);
            }
        }
    }
}

/// Game markers indexed by id and by flag.
#[derive(Debug, Default)]
pub struct MarkerSet {
    regions: BTreeMap<String, Names>,
    markers: Vec<Marker>,
    characters: Vec<Character>,
    drops: Vec<RandomDrop>,
    edition: BTreeSet<String>,
    origins: Origins,
    pieces: Vec<Piece>,
    by_person: HashMap<String, usize>,
    by_id: HashMap<String, usize>,
    by_flag: HashMap<u32, Vec<usize>>,
    /// A find with several spots -> the character who has it there.
    carriers: HashMap<usize, usize>,
    pub(crate) sign_groups: Vec<Vec<usize>>,
    dlc: bool,
    quests: Quests,
    quest_problems: Vec<String>,
}

impl MarkerSet {
    pub fn from_json(json: &str) -> Result<Self> {
        Self::from_data(serde_json::from_str(json)?)
    }

    pub fn new(markers: Vec<Marker>) -> Result<Self> {
        Self::from_data(MarkerData {
            markers,
            ..Default::default()
        })
    }

    pub fn from_data(data: MarkerData) -> Result<Self> {
        let MarkerData {
            terms: _,
            regions,
            markers,
            characters,
            drops,
            edition,
            origins,
            pieces,
        } = data;
        let mut by_id = HashMap::with_capacity(markers.len());
        let mut by_flag: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut signs: HashMap<(u32, &str), Vec<usize>> = HashMap::new();
        for (i, m) in markers.iter().enumerate() {
            // A summoning sign has no found flag. There is one victory
            // flag per fight, and a helper can have several signs.
            if m.category == "summoning_sigil"
                && let Some(until) = &m.until
                && let Some(name) = m.name.get("en")
                && !name.is_empty()
                && name != "Summon Sign"
            {
                signs.entry((until.flag, name)).or_default().push(i);
            }
            if m.id.is_empty() {
                return Err(Error::Invalid("marker_id_empty", i.to_string()));
            }
            if by_id.insert(m.id.clone(), i).is_some() {
                return Err(Error::Invalid("marker_id_repeated", m.id.clone()));
            }
            match m.flag {
                // 0 in the game files means "no flag". Otherwise
                // all such markers would merge into one group.
                Some(0) => return Err(Error::Invalid("marker_flag_zero", m.id.clone())),
                Some(flag) => by_flag.entry(flag).or_default().push(i),
                None => {}
            }
            if m.until.as_ref().is_some_and(|u| u.flag == 0) {
                return Err(Error::Invalid("marker_flag_zero", m.id.clone()));
            }
        }
        let several = by_flag.values().filter(|spots| spots.len() > 1).flatten();
        let carriers = several
            .filter_map(|&i| {
                let (_, spot) = markers[i].id.strip_prefix("lot:")?.split_once(':')?;
                Some((i, *by_id.get(&format!("npc:{spot}"))?))
            })
            .collect();
        let by_person = characters
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        let set = Self {
            sign_groups: signs.into_values().filter(|v| v.len() > 1).collect(),
            dlc: markers.iter().any(|m| m.layer == Layer::Dlc),
            characters,
            drops,
            edition,
            by_person,
            regions,
            markers,
            origins,
            pieces,
            by_id,
            by_flag,
            carriers,
            ..Default::default()
        };
        Ok(set.with_quests(Quests::builtin()))
    }

    pub(crate) fn with_quests(mut self, mut quests: Quests) -> Self {
        self.quest_problems = quests.bind(&self);
        self.quests = quests;
        self
    }

    pub fn quests(&self) -> &Quests {
        &self.quests
    }

    /// What quests were missing markers for. Those quests aren't shown.
    pub fn quest_problems(&self) -> &[String] {
        &self.quest_problems
    }

    /// Region name; the key itself if there's no translation.
    pub fn region_name<'a>(&'a self, region: &'a str, language: &str) -> &'a str {
        self.regions
            .get(region)
            .map_or(region, |names| localized(names, language))
    }

    /// Was the data built with the DLC? Without it the DLC map doesn't exist at all.
    pub fn has_dlc(&self) -> bool {
        self.dlc
    }

    pub fn all(&self) -> &[Marker] {
        &self.markers
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Is this a map fragment that uncovers a part of the picture by itself?
    pub fn opens_map(&self, id: &str) -> bool {
        self.get(id).is_some_and(|m| m.category == "map_fragment")
            && (self.pieces.iter()).any(|p| p.needs.iter().any(|need| need == id))
    }

    pub fn origins(&self) -> &Origins {
        &self.origins
    }

    /// Only exists with the Tarnished Edition.
    pub fn is_edition(&self, id: &str) -> bool {
        self.edition.contains(id)
    }

    pub fn drops(&self) -> &[RandomDrop] {
        &self.drops
    }

    pub fn characters(&self) -> &[Character] {
        &self.characters
    }

    pub fn character(&self, id: &str) -> Option<&Character> {
        self.by_person.get(id).map(|&i| &self.characters[i])
    }

    /// Every flag worth asking the save about: markers, events, characters and quests.
    pub fn flags(&self) -> BTreeSet<u32> {
        let own = self.markers.iter().flat_map(|m| {
            let until = m.until.as_ref().map(|u| u.flag);
            m.flag.into_iter().chain(until)
        });
        let places = self.markers.iter().filter_map(|m| m.place.as_ref());
        let conditions = places.flat_map(|p| p.hidden.iter().flatten().flatten());
        own.chain(self.characters.iter().flat_map(Character::flags))
            .chain(conditions.flat_map(|c| c.from..=c.to))
            .chain(self.quests.flags())
            .chain([EDITION_FLAG])
            .collect()
    }

    /// Index of the marker in `all`.
    pub fn position(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    pub fn get(&self, id: &str) -> Option<&Marker> {
        self.by_id.get(id).map(|&i| &self.markers[i])
    }

    pub fn sign_places(&self, i: usize) -> Option<&[usize]> {
        self.sign_groups
            .iter()
            .find(|group| group.contains(&i))
            .map(Vec::as_slice)
    }

    /// One fight on one layer and area. Extraction puts the sign nearest to the entrance first.
    pub fn arena_signs(&self, i: usize) -> Option<&[usize]> {
        let marker = self.markers.get(i)?;
        if marker.category != "summoning_sigil" {
            return None;
        }
        self.sign_places(i).filter(|group| {
            group.iter().all(|&j| {
                let other = &self.markers[j];
                marker.layer == other.layer && marker.region == other.region
            })
        })
    }

    /// The marker that represents a place on the map: signs of one arena share it.
    pub fn shown_place(&self, i: usize) -> usize {
        self.arena_signs(i).map_or(i, |group| group[0])
    }

    /// All markers with the same found flag.
    pub(crate) fn spots(&self, i: usize) -> &[usize] {
        let flag = self.markers[i].flag;
        flag.map_or(&[], |flag| &self.by_flag[&flag])
    }

    /// The character who has the find at this spot, if it has other spots too.
    pub fn carrier(&self, i: usize) -> Option<usize> {
        self.carriers.get(&i).copied()
    }

    /// All places of a find, including one helper's signs at one boss.
    pub fn group<'a>(&'a self, id: &'a str) -> Vec<&'a str> {
        if let Some(group) = self.position(id).and_then(|i| self.sign_places(i)) {
            return group.iter().map(|&j| self.markers[j].id.as_str()).collect();
        }
        match self.get(id).and_then(|m| m.flag) {
            Some(flag) => self.by_flag[&flag]
                .iter()
                .map(|&i| self.markers[i].id.as_str())
                .collect(),
            None => vec![id],
        }
    }
}

#[cfg(test)]
pub(crate) fn test_marker(id: &str, name_ru: &str, name_en: &str, flag: Option<u32>) -> Marker {
    Marker {
        id: id.into(),
        category: "boss".into(),
        name: [("ru", name_ru), ("en", name_en)]
            .map(|(l, n)| (l.into(), n.into()))
            .into(),
        layer: Layer::Surface,
        pos: [1.0, 2.0, 3.0],
        map: String::new(),
        flag,
        items: vec![],
        region: None,
        parent: None,
        note: Names::new(),
        links: vec![],
        until: None,
        also: vec![],
        picture: None,
        look: None,
        place: None,
        fog: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_json_with_optional_fields_missing() {
        let set = MarkerSet::from_json(
            r#"{"regions":{"limgrave":{"ru":"Лимгрейв","en":"Limgrave"}},"markers":[{"id":"grace:1",
                "category":"site_of_grace","name":{"ru":"Церковь Эллы","en":"Church of Elleh"},
                "layer":"surface","pos":[1,2,3],"region":"limgrave"}]}"#,
        )
        .unwrap();
        let name = &set.get("grace:1").unwrap().name;
        assert_eq!(localized(name, "ru"), "Церковь Эллы");
        assert_eq!(
            localized(name, "de"),
            "Church of Elleh",
            "missing language: English"
        );
        assert_eq!(localized(&[("ja".into(), "x".into())].into(), "de"), "x");
        assert_eq!(localized(&Names::new(), "ru"), "");
        assert_eq!(set.region_name("limgrave", "ru"), "Лимгрейв");
        assert_eq!(set.region_name("caelid", "ru"), "caelid");
        assert_eq!(set.get("grace:1").unwrap().flag, None);
        assert_eq!(set.get("grace:1").unwrap().until, None, "old file");
        assert!(set.get("grace:1").unwrap().also.is_empty());
    }

    #[test]
    fn until_survives_json_and_give_flags() {
        let mut bolt = test_marker("bolt", "", "", Some(7));
        bolt.until = Some(Until {
            moves: false,
            flag: 300,
            text: [("ru".into(), "до сожжения Древа Эрд".into())].into(),
        });
        let mut data = MarkerData {
            markers: vec![bolt],
            ..Default::default()
        };
        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(serde_json::from_str::<MarkerData>(&json).unwrap(), data);
        let set = MarkerSet::from_json(&json).unwrap();
        assert_eq!(set.flags(), [7, 300, EDITION_FLAG].into());
        data.markers[0].until.as_mut().unwrap().flag = 0;
        assert!(MarkerSet::from_data(data).is_err());
    }

    #[test]
    fn rejects_bad_sets() {
        let m = |id, flag| test_marker(id, "", "", flag);
        assert!(MarkerSet::new(vec![m("a", None), m("a", None)]).is_err());
        assert!(MarkerSet::new(vec![m("", None)]).is_err());
        assert!(MarkerSet::new(vec![m("a", Some(0))]).is_err());
        assert!(MarkerSet::from_json("[{").is_err());
    }

    #[test]
    fn groups_by_flag() {
        let m = |id, flag| test_marker(id, "", "", flag);
        let set = MarkerSet::new(vec![m("a", Some(7)), m("b", None), m("c", Some(7))]).unwrap();
        assert_eq!(set.group("c"), ["a", "c"]);
        assert_eq!(set.group("b"), ["b"]);
        assert_eq!(set.group("custom:1"), ["custom:1"]);
    }
}
