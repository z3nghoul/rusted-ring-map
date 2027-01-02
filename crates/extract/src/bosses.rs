//! Bosses (`GameAreaParam`) and dungeons with evergaols (`WorldMapPointParam`) -> markers.
//!
//! The table has neither a boss's name nor its rank: those come from map event scripts (the health
//! bar and the banner after victory).

use std::collections::{BTreeMap, BTreeSet};

use tracker_core::{
    Layer, Marker, MarkerData, Names,
    world::{Conversions, MapId, MapPlace, layer},
};

use crate::{
    Result,
    archive::{Game, msb_path},
    bytes::Bytes,
    formats,
    graces::{self, Texts},
};

/// Landmark icons on the game map; dungeons from `PLACES` aren't among them.
fn landmark(icon: u16) -> Option<&'static str> {
    match icon {
        23 => Some("divine_tower"),
        30 => Some("minor_erdtree"),
        3..=66 | 208..=261 => Some("landmark"),
        _ => None,
    }
}

/// Picture name of a map icon: for churches the game files don't use a number.
pub fn map_picture(icon: u16) -> String {
    match icon {
        3 => "map/Church".into(),
        // The river well has no art in the atlases, so the underground entrance icon is used.
        15 => "map/14".into(),
        icon => format!("map/{icon:02}"),
    }
}

/// Map point icon -> category, and the game area if the point is in the open world.
const PLACES: [(u16, &str, Option<u8>); 23] = [
    (4, "dungeon", None),   // catacombs
    (16, "dungeon", None),  // hero's graves
    (13, "dungeon", None),  // caves
    (14, "dungeon", None),  // tunnels
    (53, "dungeon", None),  // Ruin-Strewn Precipice
    (61, "dungeon", None),  // Fringefolk Hero's Grave
    (230, "dungeon", None), // DLC catacombs
    (231, "dungeon", None), // DLC gaols
    (232, "dungeon", None), // DLC forges
    (234, "dungeon", None), // DLC caves
    (9, "evergaol", None),
    (50, "legacy_dungeon", None),
    (51, "legacy_dungeon", None),
    (55, "legacy_dungeon", None),
    (56, "legacy_dungeon", None),
    (58, "legacy_dungeon", Some(16)), // Volcano Manor
    (59, "legacy_dungeon", None),
    (60, "legacy_dungeon", None),
    (210, "legacy_dungeon", None),
    (211, "legacy_dungeon", None),
    (213, "legacy_dungeon", None),
    (217, "legacy_dungeon", None),
    (218, "legacy_dungeon", None),
];

/// An evergaol boss is no further than this from the evergaol's map icon.
const EVERGAOL_RADIUS: f64 = 60.0;
/// The Fringefolk Hero's Grave spirit is closer in a straight line to the tutorial Stranded
/// Graveyard icon on the same map: (`GameAreaParam` row, map point).
const PARENT_FIXES: [(u32, u32); 1] = [(18000800, 180001)];
/// A form from another id family that the ids can't find: (fight flag, name before the change).
/// Radagon, then the Elden Beast.
const EARLIER_FORMS: [(u32, u32); 1] = [(19000800, 902190000)];

pub struct Bosses {
    pub data: MarkerData,
    /// Used to find the region and dungeon of other markers.
    pub world: World,
    /// Boss entity (row id or fight flag) -> id of its marker.
    pub by_entity: BTreeMap<u32, String>,
    pub skipped: Skipped,
}

/// Dungeons, regions and links between maps.
pub struct World {
    pub conversions: Conversions,
    places: Vec<Place>,
    graces: Vec<Marker>,
    /// Separate arena -> the map you enter it from.
    hosts: BTreeMap<MapId, MapId>,
}

impl World {
    pub fn region(&self, map: MapId, layer: Layer, pos: [f64; 3]) -> Option<String> {
        // An arena with no grace of its own takes its region from the
        // entrance map: in a straight line a foreign one may be closer.
        let own = map.to_string();
        let has_grace = |g: &Marker| g.map == own;
        let area = if matches!(map.0[0], 60 | 61) || self.graces.iter().any(has_grace) {
            map
        } else {
            self.hosts.get(&map).copied().unwrap_or(map)
        };
        region(&self.graces, area, layer, pos)
    }

    /// Marker of the dungeon the point is inside.
    pub fn dungeon(&self, map: MapId, at: MapPlace) -> Option<String> {
        if matches!(map.0[0], 60 | 61) {
            return None;
        }
        parent(&self.places, map, at).map(|i| self.places[i].marker.id.clone())
    }
}

/// What event scripts say about an entity.
#[derive(Default)]
struct Script {
    /// Banner type after victory.
    banners: BTreeMap<u32, u32>,
    /// `NpcName` id from the health bar.
    names: BTreeMap<u32, u32>,
    /// All health bars: (entity, screen slot, name).
    bars: BTreeSet<(u32, u32, u32)>,
    /// The same from common event arguments: a fallback.
    passed: BTreeMap<u32, u32>,
    /// Flag of a DLC forge's main reward: they have no boss.
    forge: Option<u32>,
}

impl Script {
    fn read(&mut self, instructions: &[formats::Instruction]) -> Result<()> {
        for instruction in instructions {
            let args = instruction.args;
            let words = (0..args.0.len() / 4)
                .map(|i| args.u32(i * 4))
                .collect::<Result<Vec<_>>>()?;
            match (instruction.code, words.as_slice()) {
                // Boss defeated: entity and banner type.
                ((2003, 12), &[entity, banner, ..]) => self.banner(entity, banner & 0xFF),
                // Health bar: state, entity, slot, name.
                ((2003, 11), &[_, entity, slot, name, ..]) => {
                    add(&mut self.names, entity, name);
                    if is_npc_name(name) {
                        self.bars.insert((entity, slot, name));
                    }
                }
                // Common event call: slot, event id, its arguments.
                ((2000, 0 | 6), [_, event, args @ ..]) => {
                    // Shared open world victory: flag, -, entity, banner choice.
                    if let (90005860 | 90005861, &[flag, _, entity, choice, ..]) = (*event, args) {
                        let banner = [18, 17, 16, 15].get(choice as usize).copied();
                        for id in [flag, entity] {
                            self.banner(id, banner.unwrap_or(18));
                        }
                    }
                    if let (90005555, &[flag, ..]) = (*event, args) {
                        self.forge = Some(flag);
                    }
                    for &name in args.iter().filter(|v| is_npc_name(**v)) {
                        for &entity in args.iter().filter(|v| **v > 10_000 && !is_npc_name(**v)) {
                            add(&mut self.passed, entity, name);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn banner(&mut self, entity: u32, banner: u32) {
        self.banners.entry(entity).or_insert(banner);
    }

    /// Boss names by phase. Another form is a name from the same id family on the same
    /// health bar slot: partners are visible at the same time and use different slots.
    fn boss_names(&self, row: u32, flag: u32) -> Vec<u32> {
        let near = flag..flag.saturating_add(20);
        let found = [&self.names, &self.passed].into_iter().find_map(|names| {
            let exact = [row, flag].into_iter().find_map(|id| names.get(&id));
            exact
                .or_else(|| names.range(near.clone()).map(|n| n.1).min())
                .copied()
        });
        let Some(found) = found else {
            return vec![];
        };
        let bars = || {
            let here = |e: &u32| *e == row || near.contains(e);
            self.bars.iter().filter(move |bar| here(&bar.0))
        };
        let slot = bars().find(|bar| bar.2 == found).map(|bar| bar.1);
        let mut forms: BTreeSet<u32> = bars()
            .filter(|bar| Some(bar.1) == slot && bar.2 / 10 == found / 10)
            .map(|bar| bar.2)
            .collect();
        forms.insert(found);
        let earlier = EARLIER_FORMS.iter().filter(|f| f.0 == flag).map(|f| f.1);
        earlier.chain(forms).collect()
    }
}

/// Placeholder instead of a name: "DLC dummy".
fn placeholder(name: &Names) -> bool {
    name.get("en")
        .or_else(|| name.get("ru"))
        .is_some_and(|text| text.to_lowercase().contains("dummy"))
}

/// "First / Second" in each language; identical texts aren't repeated.
fn joined(forms: impl IntoIterator<Item = Names>) -> Names {
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (language, text) in forms.into_iter().flatten() {
        let list = texts.entry(language).or_default();
        if !list.contains(&text) {
            list.push(text);
        }
    }
    texts
        .into_iter()
        .map(|(language, list)| (language, list.join(" / ")))
        .collect()
}

/// A two-phase boss keeps the name with the lower id: the first one.
fn add(names: &mut BTreeMap<u32, u32>, entity: u32, name: u32) {
    if is_npc_name(name) {
        let old = names.entry(entity).or_insert(name);
        *old = name.min(*old);
    }
}

fn is_npc_name(v: u32) -> bool {
    (900_000_000..1_000_000_000).contains(&v) || (100_000..200_000).contains(&v)
}

/// Category by banner: "legend felled", "demigod", "god slain" / "great enemy" / "enemy".
fn category(banner: Option<u32>) -> &'static str {
    match banner {
        Some(15 | 16 | 27) => "legendary_boss",
        Some(17) => "great_boss",
        _ => "boss",
    }
}

struct Boss {
    row: u32,
    flag: u32,
    map: MapId,
    source: [f64; 3],
}

/// A boss, its name and the banner type after victory.
type NamedBoss = (Boss, Names, Option<u32>);
/// Row id and victory flag.
type FightRows = Vec<(u32, u32)>;
/// What didn't become a marker: table with row id, and the reason.
type Skipped = Vec<(String, String)>;

struct Place {
    id: u32,
    category: &'static str,
    /// The dungeon's own map, not the entrance point's.
    inner: MapId,
    at: MapPlace,
    marker: Marker,
}

pub fn extract(game: &Game, grace_markers: &[Marker]) -> Result<Bosses> {
    let params = game.regulation()?;
    let table = |name: &str| formats::rows(formats::find(&params, &format!("\\{name}.param"))?);
    let place_names = Texts::load(game, "item", "PlaceName")?;
    let npc_names = Texts::load(game, "item", "NpcName")?;
    let links = table("WorldMapLegacyConvParam")?;
    let conversions = graces::conversions(&links, &table("WorldMapPointParam")?)?;
    // Separate arena -> the map you enter it from.
    let mut hosts: BTreeMap<MapId, MapId> = BTreeMap::new();
    for (_, row) in &links {
        let (from, to) = (graces::position(*row, 4)?, graces::position(*row, 0x14)?);
        hosts.entry(to.0).or_insert(from.0);
    }
    let npcs: BTreeMap<u32, Bytes> = table("NpcParam")?.into_iter().collect();
    let mut skipped = vec![];

    let (fights, rows) = fights(table("GameAreaParam")?, &mut skipped)?;
    let bosses = name_bosses(game, fights, &npcs, &npc_names, &conversions, &mut skipped)?;
    let table = table("WorldMapPointParam")?;
    let (mut places, mut landmarks) = find_places(
        table,
        &place_names,
        &conversions,
        grace_markers,
        &mut skipped,
    )?;

    // A victory announced by a dungeon script: that's how
    // a fight numbered as open world finds its catacombs.
    let mut fought_in: BTreeMap<u32, MapId> = BTreeMap::new();
    for place in places.iter_mut().filter(|p| p.category == "dungeon") {
        let script = load_script(game, place.inner)?;
        for &entity in script.banners.keys() {
            fought_in.insert(entity, place.inner);
        }
        place.marker.flag = script.forge;
    }
    let mut by_entity = BTreeMap::new();
    for (row, flag) in rows {
        if let Some((boss, ..)) = bosses.iter().find(|(boss, ..)| boss.flag == flag) {
            by_entity.extend([row, flag].map(|entity| (entity, format!("boss:{}", boss.row))));
        }
    }
    let mut world = World {
        conversions,
        places,
        graces: grace_markers.to_vec(),
        hosts,
    };

    let mut markers = boss_markers(bosses, &fought_in, &mut world);
    markers.extend(world.places.iter().map(|p| p.marker.clone()));
    markers.append(&mut landmarks);
    Ok(Bosses {
        data: MarkerData {
            // The Chapel of Anticipation and the first phases of bosses with compound names.
            terms: vec![
                place_names.get(10010),
                npc_names.get(905130000),
                npc_names.get(905220000),
            ],
            markers,
            ..Default::default()
        },
        world,
        by_entity,
        skipped,
    })
}

/// Fights by victory flag, and all table rows: id and flag.
fn fights(
    table: Vec<(u32, Bytes)>,
    skipped: &mut Skipped,
) -> Result<(BTreeMap<u32, Boss>, FightRows)> {
    // One flag on several rows is one fight: take the row whose id equals the flag.
    let mut fights: BTreeMap<u32, Boss> = BTreeMap::new();
    let mut rows = vec![];
    for (row, data) in table {
        let flag = data.u32(0x44)?;
        if flag == 0 {
            skipped.push((format!("GameAreaParam {row}"), "no victory flag".into()));
            continue;
        }
        rows.push((row, flag));
        let boss = Boss {
            row,
            flag,
            map: MapId(data.array::<3>(0x54)?),
            source: [data.f32(0x48)?, data.f32(0x4C)?, data.f32(0x50)?],
        };
        if let Some(old) = fights.get(&flag) {
            let (kept, extra) = if row == flag {
                (row, old.row)
            } else {
                (old.row, row)
            };
            skipped.push((
                format!("GameAreaParam {extra}"),
                format!("same fight as row {kept}"),
            ));
            if kept == old.row {
                continue;
            }
        }
        fights.insert(flag, boss);
    }
    Ok((fights, rows))
}

fn load_script(game: &Game, map: MapId) -> Result<Script> {
    let data = game.file(&format!("/event/{map}.emevd.dcx"))?;
    let mut script = Script::default();
    script.read(&formats::instructions(&data)?)?;
    Ok(script)
}

/// Name, victory banner and true position of each boss, from the script and file of its map.
fn name_bosses(
    game: &Game,
    fights: BTreeMap<u32, Boss>,
    npcs: &BTreeMap<u32, Bytes>,
    npc_names: &Texts,
    conversions: &Conversions,
    skipped: &mut Skipped,
) -> Result<Vec<NamedBoss>> {
    let mut scripts: BTreeMap<MapId, Script> = BTreeMap::new();
    let mut bosses = vec![];
    for (flag, mut boss) in fights {
        // Everyone has the DLC params, but only owners have its maps.
        if !game.dlc && !game.has(&msb_path(&home_map(boss.row).to_string())) {
            let row = format!("GameAreaParam {} (flag {flag})", boss.row);
            skipped.push((row, "DLC not installed".into()));
            continue;
        }
        // The fight script and the boss itself are on the map encoded in the
        // row id: in the open world it isn't always the tile from the table.
        let home = home_map(boss.row);
        let script = match scripts.entry(home) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => e.insert(load_script(game, home)?),
        };
        let ids = [boss.row, flag];
        let forms = script.boss_names(boss.row, flag);
        let mut name = joined(forms.into_iter().map(|id| npc_names.get(id)));
        let banner = ids.iter().find_map(|id| script.banners.get(id)).copied();

        let file = game.file(&msb_path(&home.to_string()))?;
        let parts = formats::map_file(&file)?.parts;
        let part = ids
            .iter()
            .find_map(|id| parts.iter().find(|p| p.entity == *id));
        if let Some(part) = part {
            if name.is_empty()
                && let Some(npc) = npcs.get(&part.npc)
            {
                name = npc_names.get(npc.u32(0x0C)?);
                // The second Tree Sentinel is named by the neighbouring tile's script, where the
                // first one stands.
                if placeholder(&name) {
                    let passed = scripts.values().find_map(|s| s.passed.get(&flag));
                    name = passed.map(|&id| npc_names.get(id)).unwrap_or_default();
                }
            }
            // The table sometimes has someone else's spot or a lost sign; then trust the map file.
            let table_place = conversions.place(boss.map, boss.source);
            if let Some(file_place) = conversions.place(home, part.pos)
                && table_place.is_none_or(|table| disagree(table, file_place))
            {
                boss.map = home;
                boss.source = part.pos;
            }
        }
        let skip = |reason: &str| {
            (
                format!("GameAreaParam {} (flag {flag})", boss.row),
                reason.to_string(),
            )
        };
        if name.is_empty() {
            skipped.push(skip(&format!("no name, {}", boss.map)));
            continue;
        }
        if conversions.place(boss.map, boss.source).is_none() {
            skipped.push(skip(&format!("no path from {} to a layer", boss.map)));
            continue;
        }
        bosses.push((boss, name, banner));
    }
    Ok(bosses)
}

/// Dungeons with evergaols, and landmarks separately.
fn find_places(
    table: Vec<(u32, Bytes)>,
    place_names: &Texts,
    conversions: &Conversions,
    grace_markers: &[Marker],
    skipped: &mut Skipped,
) -> Result<(Vec<Place>, Vec<Marker>)> {
    let mut places = vec![];
    let mut landmarks = vec![];
    for (id, row) in table {
        let icon = row.u16(0x0C)?;
        let dungeon = PLACES.iter().find(|p| p.0 == icon);
        let Some((category, area)) = dungeon
            .map(|&(_, category, area)| (category, area))
            .or_else(|| Some((landmark(icon)?, None)))
        else {
            continue;
        };
        let skip = |reason: String| (format!("WorldMapPointParam {id}"), reason);
        let text = row.u32(0x30)?;
        let name = place_names.get(text);
        if name.is_empty() {
            skipped.push(skip("no name".into()));
            continue;
        }
        let (map, source) = graces::position(row, 0x20)?;
        let Some(at) = conversions.place(map, source) else {
            skipped.push(skip(format!("no path from {map} to a layer")));
            continue;
        };
        // For an entrance from the open world the dungeon name id encodes its map: 31150 -> m31_15.
        let inner = match area {
            Some(area) => MapId([area, 0, 0]),
            None if matches!(map.0[0], 60 | 61) && text < 100_000 => {
                MapId([text / 1000, text % 1000 / 10, 0].map(|v| v as u8))
            }
            None => map,
        };
        let layer = match row.u8(0x18)? {
            1 => Layer::Surface,
            2 => Layer::Underground,
            4 => Layer::Dlc,
            other => {
                skipped.push(skip(format!("unknown layer {other}")));
                continue;
            }
        };
        let flag = if category == "legacy_dungeon" || dungeon.is_none() {
            // "Found" for a large dungeon or a landmark: it was revealed on the map.
            Some(row.u32(4)?).filter(|f| *f != 0)
        } else {
            None
        };
        let mut marker = marker(format!("place:{id}"), category, name, layer, at, map, flag);
        marker.region = region(grace_markers, inner, layer, at.pos);
        marker.picture = Some(map_picture(icon));
        if dungeon.is_none() {
            landmarks.push(marker);
            continue;
        }
        places.push(Place {
            id,
            category,
            inner,
            at,
            marker,
        });
    }
    Ok((places, landmarks))
}

/// Boss markers. Each boss also finds its dungeon, and the dungeon takes its "cleared" flag.
fn boss_markers(
    bosses: Vec<NamedBoss>,
    fought_in: &BTreeMap<u32, MapId>,
    world: &mut World,
) -> Vec<Marker> {
    let mut markers = vec![];
    // Bosses go by ascending flag, so the main one (`..800`) reaches a dungeon first.
    for (boss, name, banner) in bosses {
        let at = world
            .conversions
            .place(boss.map, boss.source)
            .expect("checked above");
        let layer = layer(boss.map, at.dlc);
        let fought = fought_in.get(&boss.row).copied().unwrap_or(boss.map);
        let parent = match PARENT_FIXES.iter().find(|fix| fix.0 == boss.row) {
            Some(fix) => world.places.iter().position(|p| p.id == fix.1),
            None => parent(&world.places, fought, at),
        };
        let mut marker = marker(
            format!("boss:{}", boss.row),
            category(banner),
            name,
            layer,
            at,
            boss.map,
            Some(boss.flag),
        );
        marker.region = world.region(fought, layer, at.pos);
        if let Some(i) = parent {
            let place = &mut world.places[i];
            marker.parent = Some(format!("place:{}", place.id));
            // A dungeon or evergaol is cleared when its main boss is defeated.
            if place.category != "legacy_dungeon" && place.marker.flag.is_none() {
                place.marker.flag = Some(boss.flag);
            }
        }
        markers.push(marker);
    }
    markers
}

/// Map from an entity id: `AABB....` for dungeons, `1XXZZ.....` and `2XXZZ.....` in the open world.
fn home_map(id: u32) -> MapId {
    let parts = if id < 100_000_000 {
        [id / 1_000_000, id / 10_000 % 100, 0]
    } else {
        let world = if id < 2_000_000_000 { 60 } else { 61 };
        [world, id / 1_000_000 % 100, id / 10_000 % 100]
    };
    MapId(parts.map(|v| v as u8))
}

/// Different points of one arena are tens or hundreds of metres apart, a table error is thousands.
fn disagree(a: MapPlace, b: MapPlace) -> bool {
    a.dlc != b.dlc || (a.pos[0] - b.pos[0]).hypot(a.pos[2] - b.pos[2]) > 500.0
}

/// The dungeon where the fight happens: the nearest of those on the same map.
fn parent(places: &[Place], map: MapId, at: MapPlace) -> Option<usize> {
    let distance = |p: &Place| (p.at.pos[0] - at.pos[0]).hypot(p.at.pos[2] - at.pos[2]);
    let nearest = |fits: &dyn Fn(&Place) -> bool| {
        places
            .iter()
            .enumerate()
            .filter(|(_, p)| p.at.dlc == at.dlc && fits(p))
            .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
            .map(|(i, _)| i)
    };
    if matches!(map.0[0], 60 | 61) {
        return nearest(&|p| p.category == "evergaol" && distance(p) <= EVERGAOL_RADIUS);
    }
    nearest(&|p| p.inner == map)
        // The Ashen Capital is the same area as Leyndell, but another map.
        .or_else(|| nearest(&|p| p.category == "legacy_dungeon" && p.inner.0[0] == map.0[0]))
}

/// Region of the nearest grace: on the same dungeon map first, otherwise on the same layer.
fn region(graces: &[Marker], map: MapId, layer: Layer, pos: [f64; 3]) -> Option<String> {
    let distance = |g: &&Marker| (g.pos[0] - pos[0]).hypot(g.pos[2] - pos[2]);
    let nearest = |fits: &dyn Fn(&Marker) -> bool| {
        graces
            .iter()
            .filter(|g| fits(g))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    };
    let map_name = map.to_string();
    let same_map = |g: &Marker| !matches!(map.0[0], 60 | 61) && g.map == map_name;
    nearest(&same_map)
        .or_else(|| nearest(&|g| g.layer == layer))?
        .region
        .clone()
}

pub fn marker(
    id: String,
    category: &str,
    name: Names,
    layer: Layer,
    at: MapPlace,
    map: MapId,
    flag: Option<u32>,
) -> Marker {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    Marker {
        id,
        category: category.into(),
        name,
        layer,
        pos: at.pos.map(round),
        map: map.to_string(),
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
    use crate::formats::Instruction;

    fn script(calls: &[((u32, u32), &[u32])]) -> Script {
        let args: Vec<Vec<u8>> = calls
            .iter()
            .map(|(_, words)| words.iter().flat_map(|w| w.to_le_bytes()).collect())
            .collect();
        let instructions: Vec<Instruction> = calls
            .iter()
            .zip(&args)
            .map(|((code, _), args)| Instruction {
                code: *code,
                args: Bytes(args),
            })
            .collect();
        let mut script = Script::default();
        script.read(&instructions).unwrap();
        script
    }

    #[test]
    fn service_name_is_not_a_name() {
        let name = |text: &str| Names::from([("en".to_string(), text.to_string())]);
        assert!(placeholder(&name("DLC dummy")));
        assert!(!placeholder(&name("Tree Sentinel")));
        assert!(!placeholder(&Names::new()));
    }

    #[test]
    fn script_gives_banner_and_name() {
        let script = script(&[
            ((2003, 12), &[10000800, 16]),
            ((2003, 11), &[1, 10000800, 0, 904750000]),
            (
                (2000, 6),
                &[0, 90005860, 1036450800, 0, 1036450340, 1, 0, 0],
            ),
            ((2000, 6), &[0, 90005870, 1036450340, 904980604, 24]),
        ]);
        assert_eq!(
            category(script.banners.get(&10000800).copied()),
            "legendary_boss"
        );
        assert_eq!(script.boss_names(10000800, 10000800), [904750000]);
        assert_eq!(
            category(script.banners.get(&1036450340).copied()),
            "great_boss"
        );
        assert_eq!(script.boss_names(1036450340, 1036450340), [904980604]);
        assert_eq!(category(None), "boss");
    }

    #[test]
    fn forms_are_joined_but_partners_are_not() {
        let script = script(&[
            ((2003, 11), &[1, 21010801, 0, 905130000]),
            ((2003, 11), &[1, 21010800, 0, 905130001]),
            // A partner of the same family on another slot, and a foreign name on the same one.
            ((2003, 11), &[1, 32050800, 0, 903350321]),
            ((2003, 11), &[1, 32050801, 1, 903350322]),
            ((2003, 11), &[1, 12030800, 0, 136100]),
            ((2003, 11), &[1, 12030810, 0, 132500]),
            ((2003, 11), &[1, 19000800, 0, 902200000]),
        ]);
        let names = |flag| script.boss_names(flag, flag);
        assert_eq!(names(21010800), [905130000, 905130001]);
        assert_eq!(names(32050800), [903350321]);
        assert_eq!(names(12030800), [136100]);
        assert_eq!(names(19000800), [902190000, 902200000]);
    }

    #[test]
    fn search_finds_either_form() {
        let form = |text: &str| Names::from([("ru".to_string(), text.to_string())]);
        let name = joined([form("Жрец-зверь"), form("Маликет"), form("Маликет")]);
        assert_eq!(name["ru"], "Жрец-зверь / Маликет");
        let mut boss = place(1, "dungeon", [13, 0, 0], 0.0).marker;
        boss.name = name;
        let index = tracker_core::SearchIndex::new([&boss]);
        assert_eq!(index.search("жрец"), [0]);
        assert_eq!(index.search("маликет"), [0]);
    }

    fn place(id: u32, category: &'static str, inner: [u8; 3], x: f64) -> Place {
        let at = MapPlace {
            dlc: false,
            pos: [x, 0.0, 0.0],
        };
        let inner = MapId(inner);
        let marker = marker(
            id.to_string(),
            category,
            Names::new(),
            Layer::Surface,
            at,
            inner,
            None,
        );
        Place {
            id,
            category,
            inner,
            at,
            marker,
        }
    }

    #[test]
    fn only_a_gross_error_overrides_the_table() {
        let at = |dlc, z| MapPlace {
            dlc,
            pos: [0.0, 0.0, z],
        };
        assert!(!disagree(at(false, 0.0), at(false, 353.0)));
        assert!(disagree(at(false, -1052.0), at(false, 1053.0)));
        assert!(disagree(at(false, 0.0), at(true, 0.0)));
    }

    #[test]
    fn map_is_read_from_the_id() {
        assert_eq!(home_map(39200800), MapId([39, 20, 0]));
        assert_eq!(home_map(1044350800), MapId([60, 44, 35]));
        assert_eq!(home_map(2051450720), MapId([61, 51, 45]));
    }

    #[test]
    fn boss_finds_its_dungeon() {
        let places = [
            place(1, "dungeon", [30, 1, 0], 0.0),
            place(2, "legacy_dungeon", [11, 0, 0], 500.0),
            place(3, "evergaol", [60, 42, 0], 1000.0),
        ];
        let at = |x| MapPlace {
            dlc: false,
            pos: [x, 0.0, 0.0],
        };
        assert_eq!(parent(&places, MapId([30, 1, 0]), at(900.0)), Some(0));
        assert_eq!(parent(&places, MapId([11, 5, 0]), at(0.0)), Some(1));
        assert_eq!(parent(&places, MapId([60, 42, 36]), at(1010.0)), Some(2));
        assert_eq!(parent(&places, MapId([60, 42, 36]), at(10.0)), None);
    }
}
