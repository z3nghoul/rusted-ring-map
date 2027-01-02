//! Items, enemies with one-time loot, invasions and plants -> markers.
//!
//! A flagged item lot (`ItemLotParam`) doesn't know where it is. Four sources tell, in order:
//! chests and items on the ground (`MSB Treasure`), enemy loot (`NpcParam`), event scripts
//! (`EMEVD`) and dialogue (`ESD`). A lot with no place goes to the report with the reason.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
};

use rayon::prelude::*;
use tracker_core::{
    Categories, Dropper, EDITION_FLAG, Goods, Item, Marker, MarkerData, Names,
    RENEWABLE_CATEGORIES, RENEWABLE_CATEGORY, RandomDrop, Until,
    world::{MapId, MapPlace, layer},
};

use crate::{
    Result,
    archive::{Game, msb_path},
    bosses::{Bosses, World, marker},
    bytes::Bytes,
    formats::{self, ASSET, DUMMY_ENEMY, ENEMY, Event, MapFile, Part},
    graces::Texts,
};

mod people;
mod puzzles;

/// Not item categories: what this part adds on top of them.
const UNIQUE: &str = "unique_enemy";
const INVASION: &str = "invasion";
/// One item is listed twice in neighbouring map files, sometimes slightly offset.
const SAME_PLACE: f64 = 6.0;
/// Bushes of one plant closer than this to each other are one marker.
const PLANT_CLUSTER: f64 = 20.0;
/// The capital before Maliketh is defeated; after that `m11_05` is loaded instead of this map.
const LEYNDELL: &str = "m11_00_00_00";
/// Set by event 900 of the common script after Maliketh
/// is defeated, which also moves on to the Ashen Capital.
const CAPITAL_BURNT: u32 = 300;

/// A character found in more places than this gets no markers: one find would flood the map.
const MANY_PLACES: usize = 3;

/// Event calls a map script starts from.
const ROOTS: [u32; 6] = [0, 50, 100, 150, 200, 250];
/// Flasks. The tutorial arena script names a boss near them, but they aren't a reward for him.
const FLASKS: u32 = 2000;
/// Common events: an invader comes to the player; the player invades through a red sign.
const INVADER_EVENT: u32 = 90005791;
const RED_SIGN_EVENT: u32 = 90005796;
/// When an invasion may start: the third argument from the end is the enabling flag.
const INVADER_GATE: u32 = 90005790;
/// The object exists only while the flag from the first argument is set.
const EDITION_OBJECT: u32 = 900005590;
/// Invasions with their own events: (entity, victory flag). Ensha, Vargram with Wilhelm, and the
/// three Great Jar knights: a fight with several enemies has one flag.
const OWN_INVASIONS: [(u32, u32); 6] = [
    (11100766, 11109656),
    (11000740, 7605),
    (11000745, 7605),
    (1047410701, 1047419201),
    (1047410702, 1047419201),
    (1047410703, 1047419201),
];

/// Friendly and neutral characters: `teamType` in `NpcParam`.
const FRIENDS: [u8; 2] = [0, 26];
/// Invisible script helpers.
const HELPER: u32 = 1000;
/// These items are why you hunt an enemy: its marker takes their category as the main one.
const GROWTH: [&str; 9] = [
    "scadutree_fragment",
    "revered_spirit_ash",
    "golden_seed",
    "sacred_tear",
    "crystal_tear",
    "memory_stone",
    "talisman_pouch",
    "map_fragment",
    "key_item",
];
/// Category groups from the most valuable to the plainest.
const VALUE: [&str; 5] = ["growth", "key", "gear", "materials", "supplies"];
/// Searched by name even if only ordinary enemies drop it.
const GEAR: [&str; 3] = ["weapon", "shield", "armor"];
/// Scarabs: their loot is one-time, but they aren't enemies.
const SCARABS: [u32; 4] = [4190, 4191, 4192, 6201];
/// Enemy model -> `NpcName` row with the kind's name. The game has no name for the rest.
const KINDS: [(u32, u32); 19] = [
    (2100, 902100300),
    (2130, 902130000),
    (2140, 902140000),
    (2500, 902500301),
    (3250, 903250600),
    (3570, 903570000),
    (3664, 903664300),
    (4020, 904020540),
    (4290, 904290310),
    (4630, 904630310),
    (4640, 904640301),
    (4770, 904770000),
    (4810, 904810600),
    (4811, 904811600),
    (4820, 904820310),
    (4910, 904910320),
    (4950, 904950600),
    (5011, 905010000),
    (5081, 905081430),
];

/// Our own name where the game texts have none: only kinds there is no doubt about.
const OWN_KINDS: [(u32, &str, &str); 5] = [
    (4490, "Живой кувшин", "Living Jar"),
    (5170, "Великан печи", "Furnace Golem"),
    (5240, "Тень нежити", "Shadow Undead"),
    // Only the boss with this model has a name of its own: Jori, Elder Inquisitor.
    (5320, "Инквизитор", "Inquisitor"),
    (5810, "Гиппопотам", "Hippopotamus"),
];
/// A boss reward is handed out by an invisible helper
/// next to it: (helper, boss). Needle Knight Leda.
const BOSS_HELPERS: [(u32, u32); 1] = [(20010725, 20010850)];
/// How to get something when the game files don't show it: (flag, hint). Checked in game.
const HINTS: [(u32, &str, &str); 3] = [
    (
        400191,
        "Появляется, когда Родерика уйдёт из лачуги",
        "Appears after Roderika leaves the shack",
    ),
    (
        400220,
        "Падает с Кеннета Хейта после его смерти",
        "Dropped by Kenneth Haight when he dies",
    ),
    (
        12057010,
        "Семечек два, но игра считает их за одно: возьми одно, перезагрузи область, и второе пропадёт. Забери оба за один заход",
        "There are two, but the game counts them as one: take one, reload the area, and the other is gone. Take both in one go",
    ),
];

pub use people::tell_apart;

pub struct Items {
    pub data: MarkerData,
    /// Upgrade materials: how many the game files hold and how many are on markers.
    pub balance: Vec<String>,
    pub skipped: Vec<(String, String)>,
}

/// The categories this part replaces.
pub fn categories() -> Vec<&'static str> {
    let mut all: Vec<_> = GOODS.iter().chain(&PLANTS).map(|g| g.0).collect();
    let more = [
        "weapon",
        "shield",
        "ammunition",
        "armor",
        "talisman",
        "ash_of_war",
        "bell_bearing",
        "remembrance",
        "sorcery",
        "incantation",
        "spirit_ashes",
        "crystal_tear",
        "crafting_material",
        "multiplayer_item",
        "tool",
        "key_item",
        "consumable",
        UNIQUE,
        INVASION,
        RENEWABLE_CATEGORIES[0],
        RENEWABLE_CATEGORIES[1],
        RENEWABLE_CATEGORIES[2],
        "merchant",
        "character",
        "imp_seal_statue",
        "martyr_effigy",
        "summoning_sigil",
        "gesture",
        "puzzle",
    ];
    all.extend(more);
    all
}

/// Category -> item ids in `EquipParamGoods`.
const GOODS: [(&str, &[(u32, u32)]); 26] = [
    ("steed_regalia", &[(2009600, 2009620)]),
    ("golden_seed", &[(10010, 10010)]),
    ("sacred_tear", &[(10020, 10020)]),
    ("scadutree_fragment", &[(2010000, 2010000)]),
    ("revered_spirit_ash", &[(2010100, 2010100)]),
    ("memory_stone", &[(10030, 10030)]),
    ("talisman_pouch", &[(10040, 10040)]),
    ("larval_tear", &[(8185, 8185), (2008033, 2008033)]),
    ("dragon_heart", &[(10060, 10060)]),
    ("great_rune", &[(191, 196), (8148, 8153), (10080, 10080)]),
    ("mending_rune", &[(8182, 8184)]),
    ("whetblade", &[(8590, 8590), (8970, 8974)]),
    ("deathroot", &[(2090, 2090)]),
    ("stonesword_key", &[(8000, 8000)]),
    ("map_fragment", &[(8600, 8618), (2008600, 2008604)]),
    ("cookbook", &[(9300, 9449), (2009300, 2009399)]),
    ("spellbook", &[(8850, 8866)]),
    ("painting", &[(8200, 8206), (2008200, 2008202)]),
    ("cracked_pot", &[(9500, 9500), (2009500, 2009500)]),
    ("ritual_pot", &[(9501, 9501)]),
    ("perfume_bottle", &[(9510, 9510)]),
    ("rune_arc", &[(190, 190)]),
    ("golden_rune", &[(2900, 2919), (2002950, 2002960)]),
    ("ruin_fragment", &[(1760, 1760)]),
    (
        "smithing_stone",
        &[(10100, 10107), (10160, 10167), (10200, 10200)],
    ),
    ("ancient_smithing_stone", &[(10140, 10140), (10168, 10168)]),
];

/// Same for plants: they come both as item lots and as map objects.
const PLANTS: [(&str, &[(u32, u32)]); 6] = [
    ("trinas_lily", &[(20651, 20651)]),
    ("miquellas_lily", &[(20653, 20653)]),
    ("sacramental_bud", &[(20753, 20753)]),
    ("glovewort", &[(10900, 10908)]),
    ("great_glovewort", &[(10909, 10909), (10919, 10919)]),
    ("ghost_glovewort", &[(10910, 10918)]),
];

/// Item category by table and id, and for goods also by `goodsType` and `sortGroupId`.
fn goods_category(id: u32, kind: u8, sort: u8) -> &'static str {
    let listed = GOODS
        .iter()
        .chain(&PLANTS)
        .find(|(_, ids)| ids.iter().any(|(from, to)| (*from..=*to).contains(&id)));
    if let Some((category, _)) = listed {
        return category;
    }
    match (kind, sort) {
        (0, 120) => "multiplayer_item",
        (1, 80 | 90) => "bell_bearing",
        (1, 60) | (9, _) => "tool",
        (1 | 12, _) => "key_item",
        (2, _) => "crafting_material",
        (3, _) => "remembrance",
        (5 | 17, _) => "sorcery",
        (16 | 18, _) => "incantation",
        (7 | 8, _) => "spirit_ashes",
        (10, _) => "crystal_tear",
        _ => "consumable",
    }
}

/// By `wepType`: shields, including thrusting ones, and ammunition.
fn weapon_category(kind: u16) -> &'static str {
    match kind {
        65 | 67 | 69 | 90 => "shield",
        81 | 83 | 85 | 86 => "ammunition",
        _ => "weapon",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum Table {
    Map,
    Enemy,
}

/// `ItemLotParam` row id.
type Lot = (Table, u32);

struct Thing {
    ash: Option<Item>,
    category: &'static str,
    item: Item,
    picture: String,
}

/// An `ItemLotParam` row: the flag and the most likely item, if there is one and it has a name.
struct Row {
    flag: u32,
    thing: Option<Thing>,
    /// All gear of a flagless row: it drops at random, any number of times.
    random: Vec<Item>,
}

struct Lots(BTreeMap<Lot, Row>);

impl Lots {
    /// Lots form a chain of consecutive ids: a chest gives the whole chain.
    fn chain(&self, (table, first): Lot) -> impl Iterator<Item = (Lot, &Row)> {
        (first..=u32::MAX).map_while(move |id| Some(((table, id), self.0.get(&(table, id))?)))
    }

    /// Flagged lots of the chain: one flag is one find.
    fn finds(&self, first: Lot) -> BTreeMap<u32, Vec<Lot>> {
        let mut finds: BTreeMap<u32, Vec<Lot>> = BTreeMap::new();
        for (lot, row) in self.chain(first).filter(|(_, row)| row.flag != 0) {
            finds.entry(row.flag).or_default().push(lot);
        }
        finds
    }
}

struct Npc {
    name: Names,
    /// `NpcName` row.
    name_id: u32,
    team: u8,
    lots: Vec<Lot>,
    /// Category of a scarab that refills flasks.
    refill: Option<&'static str>,
}

/// A map object you pick up: plant, stone, firefly.
struct Pickup {
    lot: u32,
    renewable: bool,
}

struct Tables {
    lionel: Names,
    imbued_key: Names,
    lots: Lots,
    npcs: HashMap<u32, Npc>,
    pickups: HashMap<u32, Pickup>,
    kinds: HashMap<u32, Names>,
    /// Names of ordinary enemies, for random drops.
    common: HashMap<u32, Names>,
    /// Upgrade materials that merchants sell one at a time: flag and category.
    sold: BTreeMap<u32, &'static str>,
    /// Shop rows.
    goods: BTreeMap<u32, Goods>,
    /// Bell bearing names by the "handed in" flag.
    bells: HashMap<u32, Names>,
    /// Scrolls and prayerbooks you give to teachers.
    books: BTreeMap<u32, Item>,
    /// Martyr Effigies: flag, tile and position.
    pools: Vec<(u32, MapId, [f64; 3])>,
    /// Name and picture of gesture items.
    gestures: HashMap<u32, (Names, String)>,
}

impl Tables {
    fn bell(&self, given: u32) -> Option<Names> {
        self.bells.get(&given).cloned()
    }

    fn load(game: &Game) -> Result<Self> {
        let params = game.regulation()?;
        let table = |name: &str| formats::rows(formats::find(&params, &format!("\\{name}.param"))?);
        let texts = |kind| Texts::load(game, "item", kind);
        let gear = Gear {
            names: [
                texts("GoodsName")?,
                texts("WeaponName")?,
                texts("ProtectorName")?,
                texts("AccessoryName")?,
                texts("GemName")?,
            ],
            goods: table("EquipParamGoods")?.into_iter().collect(),
            weapons: table("EquipParamWeapon")?.into_iter().collect(),
            custom: table("EquipParamCustomWeapon")?.into_iter().collect(),
            armor: table("EquipParamProtector")?.into_iter().collect(),
            talismans: table("EquipParamAccessory")?.into_iter().collect(),
            ashes: table("EquipParamGem")?.into_iter().collect(),
        };
        let lots = read_lots(
            &gear,
            [
                (Table::Map, table("ItemLotParam_map")?),
                (Table::Enemy, table("ItemLotParam_enemy")?),
            ],
        )?;
        let shop = table("ShopLineupParam")?;
        let sold = sold_growth(&gear, &shop)?;
        let materials = table("EquipMtrlSetParam")?.into_iter().collect();
        let goods = shop_goods(&gear, &shop, &materials)?;
        // The "bearing handed in" flags follow the order of bearing ids.
        let bells = [(8910, 11_109_710, 56), (2_008_900, 11_109_790, 10)]
            .into_iter()
            .flat_map(|(first, flag, count)| (0..count).map(move |i| (flag + i, first + i)))
            .map(|(flag, id)| (flag, gear.goods_name(id)))
            .filter(|(_, name)| !name.is_empty())
            .collect();
        let mut books = BTreeMap::new();
        for id in people::BOOKS {
            if let Some(thing) = gear.thing(1, id, 1)? {
                books.insert(id, thing.item);
            }
        }

        let mut pools = vec![];
        for (id, row) in table("SignPuddleParam")? {
            if id != 0 {
                pools.push(people::pool(id, row)?);
            }
        }

        let npc_names = texts("NpcName")?;
        let kinds = KINDS
            .iter()
            .map(|&(model, text)| (model, npc_names.get(text)))
            .chain(OWN_KINDS.map(|(model, ru, en)| (model, names_of(ru, en))))
            .collect();
        let mut gestures = HashMap::new();
        for id in puzzles::gestures() {
            if let Some(thing) = gear.thing(1, id, 1)? {
                gestures.insert(id, (thing.item.name, thing.picture));
            }
        }
        let npcs = read_npcs(table("NpcParam")?, &npc_names)?;
        let pickups = read_pickups(table("AssetEnvironmentGeometryParam")?)?;
        Ok(Self {
            lots,
            lionel: npc_names.get(132900),
            imbued_key: gear.goods_name(8186),
            npcs,
            pickups,
            kinds,
            common: common_enemies(),
            sold,
            goods,
            bells,
            books,
            pools,
            gestures,
        })
    }
}

/// Item tables and their names.
struct Gear<'a> {
    /// In item kind order, starting with the first.
    names: [Texts; 5],
    goods: HashMap<u32, Bytes<'a>>,
    weapons: HashMap<u32, Bytes<'a>>,
    custom: HashMap<u32, Bytes<'a>>,
    armor: HashMap<u32, Bytes<'a>>,
    talismans: HashMap<u32, Bytes<'a>>,
    ashes: HashMap<u32, Bytes<'a>>,
}

impl Gear<'_> {
    fn goods_name(&self, id: u32) -> Names {
        self.names[0].get(id)
    }

    /// Item by kind and id; `None` if there is none or it has no name.
    fn thing(&self, kind: u32, id: u32, count: u8) -> Result<Option<Thing>> {
        // EquipParamCustomWeapon holds both weapons and removable Ashes of War.
        let (kind, id, ash) = match (kind, self.custom.get(&id)) {
            (6, Some(row)) => (
                2,
                row.u32(0)?,
                self.thing(5, row.u32(4)?, 1)?.map(|t| t.item),
            ),
            _ => (kind, id, None),
        };
        // A weapon id also encodes the infusion and upgrade level.
        let id = if kind == 2 { id / 10_000 * 10_000 } else { id };
        let category = match kind {
            1 => match self.goods.get(&id) {
                Some(row) => goods_category(id, row.u8(0x3E)?, row.u8(0x72)?),
                None => return Ok(None),
            },
            2 => match self.weapons.get(&id) {
                Some(row) => weapon_category(row.u16(0x1A6)?),
                None => return Ok(None),
            },
            3 => "armor",
            4 => "talisman",
            5 => "ash_of_war",
            _ => return Ok(None),
        };
        // Where `iconId` sits in the row.
        let (rows, at) = match kind {
            1 => (&self.goods, 0x30),
            2 => (&self.weapons, 0xBE),
            3 => (&self.armor, 0xA6),
            4 => (&self.talismans, 0x26),
            _ => (&self.ashes, 0x04),
        };
        let Some(row) = rows.get(&id) else {
            return Ok(None);
        };
        let picture = format!("item/{}", row.u16(at)?);
        let name = self.names[kind as usize - 1].get(id);
        let unused = name.values().any(|n| n.starts_with("[ERROR]"));
        Ok((!name.is_empty() && !unused).then(|| Thing {
            ash,
            category,
            picture: picture.clone(),
            item: Item {
                picture: Some(picture),
                category: Some(category.into()),
                name,
                count: count.max(1).into(),
            },
        }))
    }
}

fn read_lots(gear: &Gear, tables: [(Table, Vec<(u32, Bytes)>); 2]) -> Result<Lots> {
    let mut lots = BTreeMap::new();
    for (which, rows) in tables {
        for (id, row) in rows {
            let common = row.u32(0x80)?;
            let mut random = vec![];
            let mut best: Option<(u16, u32, u32, u8, u32)> = None;
            for slot in 0..8 {
                let item = row.u32(slot * 4)?;
                let chance = row.u16(0x40 + slot * 2)?;
                // Nothing in this game version uses the per-item flag.
                let own = row.u32(0x60 + slot * 4)?;
                let kind = row.u32(0x20 + slot * 4)?;
                if item != 0 && chance > 0 && common == 0 && own == 0 {
                    let found = gear.thing(kind, item, 1)?;
                    let found = found.filter(|t| GEAR.contains(&t.category));
                    random.extend(found.map(|t| t.item));
                }
                if item != 0 && best.is_none_or(|(c, ..)| chance > c) {
                    best = Some((chance, kind, item, row.u8(0x8A + slot)?, own));
                }
            }
            let row = match best {
                Some((_, kind, item, count, own)) => Row {
                    flag: if own == 0 { common } else { own },
                    thing: gear.thing(kind, item, count)?,
                    random,
                },
                None => Row {
                    flag: common,
                    thing: None,
                    random,
                },
            };
            lots.insert((which, id), row);
        }
    }
    Ok(Lots(lots))
}

/// Upgrade materials sold one at a time: flag and category.
fn sold_growth(gear: &Gear, rows: &[(u32, Bytes)]) -> Result<BTreeMap<u32, &'static str>> {
    let mut sold = BTreeMap::new();
    for (_, row) in rows {
        let (flag, count, kind) = (row.u32(0x0C)?, row.u16(0x14)?.cast_signed(), row.u8(0x17)?);
        if flag != 0 && count > 0 && kind == 3 {
            let item = gear.thing(1, row.u32(0)?, 1)?.map(|t| t.category);
            if let Some(category) = item.filter(|c| GROWTH.contains(c)) {
                sold.insert(flag, category);
            }
        }
    }
    Ok(sold)
}

fn shop_goods(
    gear: &Gear,
    rows: &[(u32, Bytes)],
    materials: &HashMap<u32, Bytes>,
) -> Result<BTreeMap<u32, Goods>> {
    let mut shop = BTreeMap::new();
    for (id, row) in rows {
        let (flag, count, kind) = (row.u32(0x0C)?, row.u16(0x14)?.cast_signed(), row.u8(0x17)?);
        // Further rows are tailors and smiths, not goods.
        if !(100_000..103_000).contains(id) {
            continue;
        }
        // Shops and lots order the item kinds differently.
        let Some(&kind) = [2, 3, 4, 1, 5, 6].get(usize::from(kind)) else {
            continue;
        };
        let per_purchase = row.u16(0x1A)?.min(255) as u8;
        let Some(thing) = gear.thing(kind, row.u32(0)?, per_purchase)? else {
            continue;
        };
        // Remembrance exchange: paid with an item, not runes.
        let material = materials
            .get(&row.u32(0x08)?)
            .map(|m| m.u32(0))
            .transpose()?;
        let (price, currency) = match (material, row.u8(0x18)?) {
            (Some(item), _) => (1, gear.goods_name(item)),
            (None, 1) => (row.u32(0x04)?, gear.goods_name(10060)),
            (None, 2) => (row.u32(0x04)?, gear.goods_name(1290)),
            (None, 5) => (row.u32(0x04)?, gear.goods_name(2_008_011)),
            (None, _) => (row.u32(0x04)?, Names::new()),
        };
        let limited = flag != 0 && count > 0;
        let release = row.u32(0x10)?;
        shop.insert(
            *id,
            Goods {
                ash: thing.ash,
                item: thing.item,
                category: thing.category.into(),
                price,
                currency,
                stock: limited.then_some(flag),
                quantity: if limited { count as u32 } else { 0 },
                release: (release != 0).then_some(release),
                after: None,
            },
        );
    }
    Ok(shop)
}

fn read_npcs(rows: Vec<(u32, Bytes)>, npc_names: &Texts) -> Result<HashMap<u32, Npc>> {
    let mut npcs = HashMap::new();
    for (id, row) in rows {
        let mut name = npc_names.get(row.u32(0x0C)?);
        if name
            .get("en")
            .is_some_and(|n| n.to_lowercase().contains("dummy"))
        {
            name.clear();
        }
        let lots = [(Table::Enemy, 0x30), (Table::Map, 0x34)]
            .into_iter()
            .map(|(table, at)| Ok((table, row.u32(at)?)))
            .collect::<Result<Vec<Lot>>>()?;
        let team = row.u8(0x133)?;
        let refill = match (row.u16(0x236)?, row.u16(0x238)?) {
            (1.., _) => Some("crimson_scarab"),
            (_, 1..) => Some("cerulean_scarab"),
            _ => None,
        };
        let npc = Npc {
            name,
            name_id: row.u32(0x0C)?,
            team,
            lots,
            refill,
        };
        npcs.insert(id, npc);
    }
    Ok(npcs)
}

fn read_pickups(rows: Vec<(u32, Bytes)>) -> Result<HashMap<u32, Pickup>> {
    let mut pickups = HashMap::new();
    for (id, row) in rows {
        let lot = row.u32(0xB8)?;
        // A one-time thing disappears for good: both bits set and no second lot.
        let once = row.u8(0x3C)? >> 5 & 1 == 1 && row.u8(0x102)? >> 1 & 1 == 1;
        if lot.cast_signed() > 0 {
            let renewable = !once;
            pickups.insert(id, Pickup { lot, renewable });
        }
    }
    Ok(pickups)
}

/// One map file with its scripts.
struct Map {
    name: String,
    /// World tile the coordinates are measured from, and the offset for large tiles.
    id: MapId,
    shift: f64,
    file: MapFile,
    runs: Vec<Run>,
}

/// One script event run: its id and the commands with arguments substituted.
struct Run {
    event: u32,
    /// Call arguments.
    args: Vec<u32>,
    code: Vec<((u32, u32), Vec<u32>)>,
}

impl Run {
    fn all(&self, code: (u32, u32)) -> impl Iterator<Item = &[u32]> {
        self.code
            .iter()
            .filter(move |c| c.0 == code)
            .map(|c| c.1.as_slice())
    }

    fn lots(&self) -> impl Iterator<Item = u32> {
        self.all((2003, 4))
            .chain(self.all((2003, 36)))
            .filter_map(|args| args.first().copied())
            .filter(|&lot| lot != 0)
    }

    /// Whose defeat ends the event.
    fn victory(&self) -> Option<u32> {
        self.all((2003, 12)).find_map(|args| args.first().copied())
    }

    fn words(&self) -> impl Iterator<Item = u32> {
        self.code.iter().flat_map(|c| c.1.iter().copied())
    }
}

/// `mAA_BB_CC_DN`: for large open world tiles N is a power of two, and positions in them are
/// measured from the middle.
fn cell(name: &str) -> Result<(MapId, f64)> {
    let part = |i: usize| -> Result<u8> { Ok(name.get(i..i + 2).unwrap_or_default().parse()?) };
    let (area, x, z, version) = (part(1)?, part(4)?, part(7)?, part(10)?);
    if !matches!(area, 60 | 61) {
        return Ok((MapId([area, x, z]), 0.0));
    }
    let size = version % 10;
    let shift = f64::from((1u32 << size) - 1) * 128.0;
    Ok((MapId([area, x << size, z << size]), shift))
}

fn words(args: &[u8]) -> Vec<u32> {
    let whole = args.as_chunks::<4>().0;
    whole.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

/// Expands common event calls, starting from the root ones.
fn runs(own: &BTreeMap<u32, Event>, common: &BTreeMap<u32, Event>) -> Vec<Run> {
    fn call(
        files: [&BTreeMap<u32, Event>; 2],
        event: u32,
        args: &[u8],
        depth: usize,
        out: &mut Vec<Run>,
    ) {
        let Some(found) = files.iter().find_map(|f| f.get(&event)) else {
            return;
        };
        let code = found.call(args);
        out.push(Run {
            event,
            args: words(args),
            code: code.iter().map(|c| (c.0, words(&c.1))).collect(),
        });
        // The game never goes deeper than four calls, but a cycle is possible.
        if depth == 4 {
            return;
        }
        for (_, args) in code.iter().filter(|c| matches!(c.0, (2000, 0 | 6))) {
            if let (Some(&event), Some(rest)) = (words(args).get(1), args.get(8..)) {
                call(files, event, rest, depth + 1, out);
            }
        }
    }
    let mut out = vec![];
    for root in ROOTS {
        call([own, common], root, &[], 0, &mut out);
    }
    out
}

fn load_maps(game: &Game) -> Result<Vec<Map>> {
    let script = |name: &str| -> Result<BTreeMap<u32, Event>> {
        let path = format!("/event/{name}.emevd.dcx");
        if !game.has(&path) {
            return Ok(BTreeMap::new());
        }
        formats::events(&game.file(&path)?)
    };
    let common = script("common_func")?;
    let load = |name: String| -> Result<Map> {
        let (id, shift) = cell(&name)?;
        Ok(Map {
            file: formats::map_file(&game.file(&msb_path(&name))?)?,
            runs: runs(&script(&name)?, &common),
            name,
            id,
            shift,
        })
    };
    let mut maps = game
        .maps()
        .into_par_iter()
        .map(load)
        .collect::<Result<Vec<_>>>()?;
    // A normal tile beats a large one, and the world before an event beats the one after.
    maps.sort_by_key(|m| (m.name[10..].to_string(), m.name.clone()));
    // The common script runs on every map and has no objects of its own.
    maps.push(Map {
        name: "common".into(),
        id: MapId([0; 3]),
        shift: 0.0,
        file: MapFile::default(),
        runs: runs(&script("common")?, &common),
    });
    Ok(maps)
}

/// An object: map index and index in its list.
type Spot = (usize, usize);

/// Who hands out a lot from a script.
enum Giver {
    Nobody,
    Boss(Spot),
    Enemy(Spot),
    Object(Spot),
}

struct Scene<'a> {
    maps: &'a [Map],
    tables: &'a Tables,
    world: &'a World,
    /// Script entity -> object.
    entities: HashMap<u32, Spot>,
}

impl Scene<'_> {
    fn part(&self, (map, part): Spot) -> &Part {
        &self.maps[map].file.parts[part]
    }

    /// Object name for an `id`: the map and the name in it. In large tiles the
    /// object's normal tile is appended to the name: `m61_45_47_00-c5170_9001`.
    fn object(&self, spot: Spot) -> [&str; 2] {
        let name = &self.part(spot).name;
        match name.split_once('-') {
            Some((map, object)) if map.starts_with('m') => [map, object],
            _ => [&self.maps[spot.0].name, name],
        }
    }

    /// Number from a model name: `c4020_9000` -> 4020, `AEG099_651_9000` -> 99651.
    fn model(&self, spot: Spot) -> Option<u32> {
        let [_, name] = self.object(spot);
        if let Some(rest) = name.strip_prefix("AEG") {
            let mut parts = rest.split('_');
            let (group, model) = (parts.next()?, parts.next()?);
            return Some(group.parse::<u32>().ok()? * 1000 + model.parse::<u32>().ok()?);
        }
        name.get(1..5)?.parse().ok()
    }

    fn source(&self, spot: Spot) -> [f64; 3] {
        let shift = self.maps[spot.0].shift;
        let [x, y, z] = self.part(spot).pos;
        [x + shift, y, z + shift]
    }

    fn place(&self, spot: Spot) -> Option<MapPlace> {
        let id = self.maps[spot.0].id;
        self.world.conversions.place(id, self.source(spot))
    }

    fn npc(&self, spot: Spot) -> Option<&Npc> {
        self.tables.npcs.get(&self.part(spot).npc)
    }

    fn marker(&self, id: String, category: &str, name: Names, spot: Spot) -> Option<Marker> {
        let (map, at) = (&self.maps[spot.0], self.place(spot)?);
        let layer = layer(map.id, at.dlc);
        let mut marker = marker(id, category, name, layer, at, map.id, None);
        marker.map.clone_from(&map.name);
        marker.region = self.world.region(map.id, layer, at.pos);
        marker.parent = self.world.dungeon(map.id, at);
        Some(marker)
    }

    fn enemy_mentioned(&self, run: &Run) -> Option<Spot> {
        self.mentioned(run, |kind| kind == ENEMY)
    }

    fn mentioned(&self, run: &Run, fits: impl Fn(u32) -> bool) -> Option<Spot> {
        run.words()
            .filter(|&w| w > 10_000)
            .filter_map(|w| self.entities.get(&w))
            .copied()
            .find(|&spot| fits(self.part(spot).kind))
    }

    /// Who sets flags: a boss victory often gives its reward through a flag in another script.
    fn setters(&self) -> HashMap<u32, (Spot, bool)> {
        let mut setters = HashMap::new();
        for run in self.maps.iter().flat_map(|m| &m.runs) {
            let boss = run.victory().and_then(|e| self.entities.get(&e).copied());
            let Some(spot) = boss.or_else(|| self.enemy_mentioned(run)) else {
                continue;
            };
            for args in run.all((2003, 66)).chain(run.all((2003, 69))) {
                if let [_, flag, 1, ..] = *args
                    && flag > 1000
                {
                    setters.entry(flag).or_insert((spot, boss.is_some()));
                }
            }
        }
        setters
    }

    fn giver(&self, run: &Run, setters: &HashMap<u32, (Spot, bool)>) -> Giver {
        let boss = run.victory().and_then(|e| self.entities.get(&e).copied());
        if let Some(spot) = boss {
            return Giver::Boss(spot);
        }
        if let Some(spot) = self.enemy_mentioned(run) {
            return Giver::Enemy(spot);
        }
        if let Some(spot) = self.mentioned(run, |_| true) {
            return Giver::Object(spot);
        }
        match run.words().find_map(|w| setters.get(&w)) {
            Some(&(spot, true)) => Giver::Boss(spot),
            Some(&(spot, false)) => Giver::Enemy(spot),
            None => Giver::Nobody,
        }
    }

    /// Removes repeats of one spot from neighbouring files, keeping the first.
    fn distinct(&self, spots: &[Spot]) -> Vec<Spot> {
        let mut kept: Vec<(Spot, MapPlace)> = vec![];
        // The same object of the same tile before and
        // after a world event: last two digits of the map.
        let same = |a: Spot, b: Spot| {
            let ([map_a, a], [map_b, b]) = (self.object(a), self.object(b));
            a == b && map_a.get(..9) == map_b.get(..9)
        };
        for &spot in spots {
            if let Some(at) = self.place(spot)
                && !kept
                    .iter()
                    .any(|&(old, k)| near(k, at, SAME_PLACE) || same(old, spot))
            {
                kept.push((spot, at));
            }
        }
        kept.into_iter().map(|(spot, _)| spot).collect()
    }

    /// Missable: it only lies in the capital before the burning.
    fn until(&self, spots: &[Spot]) -> Option<Until> {
        let lost = spots.iter().all(|s| self.maps[s.0].name == LEYNDELL);
        lost.then(capital_burnt)
    }

    fn is_scarab(&self, spot: Spot) -> bool {
        self.part(spot).kind == ENEMY && self.model(spot).is_some_and(|m| SCARABS.contains(&m))
    }

    /// Any enemy except scarabs: strength and model don't
    /// matter. Bosses and invaders are found earlier.
    fn is_enemy(&self, spot: Spot) -> bool {
        self.part(spot).kind == ENEMY
            && self
                .npc(spot)
                .is_some_and(|npc| !FRIENDS.contains(&npc.team))
            && !self.is_scarab(spot)
            && self.model(spot) != Some(HELPER)
    }

    /// An enemy's name; the game has none for most ordinary ones.
    fn enemy_name(&self, spot: Spot) -> Option<&Names> {
        let kind = || self.tables.kinds.get(&self.model(spot)?);
        let own = self.npc(spot).map(|npc| &npc.name);
        own.filter(|n| !n.is_empty()).or_else(kind)
    }
}

fn near(a: MapPlace, b: MapPlace, distance: f64) -> bool {
    let [dx, dy, dz] = [0, 1, 2].map(|i| a.pos[i] - b.pos[i]);
    a.dlc == b.dlc && dx.hypot(dy).hypot(dz) < distance
}

pub fn capital_burnt() -> Until {
    Until {
        moves: false,
        flag: CAPITAL_BURNT,
        text: [
            ("ru", "победа над Маликетом, столица станет пепельной"),
            ("en", "Maliketh is defeated and the capital turns to ash"),
        ]
        .map(|(l, t)| (l.into(), t.into()))
        .into(),
    }
}

/// Graces and bosses of the old capital vanish with it.
pub fn mark_missable(data: &mut MarkerData) {
    for marker in &mut data.markers {
        // Places that stay on the map after the burning.
        let kept = [
            "legacy_dungeon",
            "landmark",
            "divine_tower",
            "minor_erdtree",
        ];
        if marker.map == LEYNDELL && !kept.contains(&marker.category.as_str()) {
            marker.until = Some(capital_burnt());
        }
    }
}

/// Lots from dialogue: talk script id -> lots.
fn talks(game: &Game, tables: &Tables) -> Result<BTreeMap<u32, Vec<Lot>>> {
    let mut talks: BTreeMap<u32, Vec<Lot>> = BTreeMap::new();
    let paths: Vec<String> = (10..=61)
        .flat_map(|area| (0..100).map(move |x| format!("m{area}_{x:02}_00_00")))
        .map(|map| format!("/script/talk/{map}.talkesdbnd.dcx"))
        .filter(|path| game.has(path))
        .collect();
    for path in paths {
        let data = game.file(&path)?;
        for file in formats::container(&data)? {
            let name = file.name.rsplit(['\\', '/']).next().unwrap_or_default();
            let id = name.strip_prefix('t').and_then(|n| n.split('.').next());
            let Some(Ok(talk)) = id.map(str::parse) else {
                continue;
            };
            // The "number" instruction of the talk language:
            // 0x82, four bytes; 0xA1 closes the argument.
            for w in file.data(&data)?.windows(6) {
                if let [0x82, a, b, c, d, 0xA1] = *w {
                    let lot = (Table::Map, u32::from_le_bytes([a, b, c, d]));
                    if lot.1 >= 1000 && tables.lots.0.contains_key(&lot) {
                        talks.entry(talk).or_default().push(lot);
                    }
                }
            }
        }
    }
    Ok(talks)
}

/// Where a lot was found, and why it may still not become a marker.
#[derive(Default)]
struct Sources {
    /// Lot -> objects: chests and enemies, scripts and dialogue for the rest.
    spots: BTreeMap<Lot, Vec<Spot>>,
    reasons: BTreeMap<Lot, String>,
}

impl Sources {
    fn add(&mut self, tables: &Tables, first: Lot, spot: Spot) {
        for (lot, row) in tables.lots.chain(first) {
            if row.flag != 0 {
                self.spots.entry(lot).or_default().push(spot);
            }
        }
    }

    fn explain(&mut self, tables: &Tables, first: Lot, reason: &str) {
        for (lot, row) in tables.lots.chain(first) {
            if row.flag != 0 {
                self.reasons.entry(lot).or_insert_with(|| reason.into());
            }
        }
    }
}

/// Appends loot to bosses and creates new markers for everything else.
pub fn extract(game: &Game, bosses: &mut Bosses, graces: &[Marker]) -> Result<Items> {
    let tables = Tables::load(game)?;
    let maps = load_maps(game)?;
    let mut entities = HashMap::new();
    for (m, map) in maps.iter().enumerate() {
        for (p, part) in map.file.parts.iter().enumerate() {
            if part.entity != 0 {
                entities.entry(part.entity).or_insert((m, p));
            }
        }
    }
    let scene = Scene {
        maps: &maps,
        tables: &tables,
        world: &bosses.world,
        entities,
    };
    let dialogues = talks(game, &tables)?;
    let sources = find_sources(&scene, &dialogues);
    let with_lots: HashSet<Spot> = sources.spots.values().flatten().copied().collect();
    let (invaders, by_entity) = invaders(&scene);
    let mut owners = bosses.by_entity.clone();
    owners.extend(by_entity);
    for (helper, boss) in BOSS_HELPERS {
        if let Some(id) = owners.get(&boss).cloned() {
            owners.insert(helper, id);
        }
    }
    // Bosses and invaders already have markers; the loot is added to them.
    let known = bosses.data.markers.drain(..).chain(invaders).collect();
    let mut items = lot_markers(&scene, sources, known, &owners);
    // Anna's doll: the reversible ash exchange sets no "obtained" flag.
    let entity = 2051460700;
    if let Some(&spot) = scene.entities.get(&entity) {
        let lot = (Table::Map, 107800);
        if dialogues
            .get(&scene.part(spot).talk)
            .is_some_and(|v| v.contains(&lot))
            && let Some(thing) = tables.lots.0.get(&lot).and_then(|r| r.thing.as_ref())
            && let Some(mut marker) = scene.marker(
                format!("lot:{}:{entity}", lot.1),
                thing.category,
                thing.item.name.clone(),
                spot,
            )
        {
            give(&mut marker, &[thing]);
            items.data.markers.push(marker);
        }
    }
    let (found, bosses_back) = items
        .data
        .markers
        .drain(..)
        .partition(|m| categories().contains(&m.category.as_str()));
    items.data.markers = found;
    bosses.data.markers = bosses_back;
    items.skipped.extend(doubtful(&scene));
    let scarabs = flask_scarabs(&scene, &with_lots, &mut items.skipped);
    items.data.markers.extend(scarabs);
    items.data.markers.extend(pickups(&scene));
    let fights: Vec<Marker> = bosses
        .data
        .markers
        .iter()
        .chain(items.data.markers.iter().filter(|m| m.category == INVASION))
        .cloned()
        .collect();
    let persons = people::extract(&scene, &fights);
    items.data.markers.extend(persons.markers);
    items.data.characters = persons.characters;
    items.data.drops = random_drops(&scene);
    people::releases(&scene, &bosses.data.markers, &mut items.data.characters);
    items.skipped.extend(persons.doubts);
    let statues = people::statues(&scene, &items.data.markers);
    items.data.markers.extend(statues);
    items.data.edition = edition(&scene, &items.data.markers);
    puzzles::extract(&scene, &mut items, &mut bosses.data.markers, graces);
    Ok(items)
}

/// Finds the script only enables with the Tarnished Edition: items and invasions.
fn edition(scene: &Scene, markers: &[Marker]) -> BTreeSet<String> {
    let runs = || scene.maps.iter().flat_map(|m| &m.runs);
    // Flags the script sets after waiting for the edition.
    let waits = |run: &&Run| run.all((3, 0)).any(|w| w.get(1) == Some(&EDITION_FLAG));
    let allowed: HashSet<u32> = runs()
        .filter(waits)
        .flat_map(|run| run.all((2003, 66)))
        .filter_map(|w| match *w {
            [_, flag, 1] => Some(flag),
            _ => None,
        })
        .collect();
    let mut objects = HashSet::new();
    let mut flags = HashSet::new();
    for run in runs() {
        match *run.args.as_slice() {
            [EDITION_FLAG, entity, ..] if run.event == EDITION_OBJECT => {
                objects.extend(scene.entities.get(&entity).map(|&s| scene.object(s)));
            }
            [_, flag, .., gate, _, _] if run.event == INVADER_GATE && allowed.contains(&gate) => {
                flags.insert(flag);
            }
            _ => {}
        }
    }
    let gated = |m: &&Marker| {
        let object = objects.iter().any(|[map, name]| {
            m.id.starts_with("lot:") && m.id.ends_with(&format!(":{map}:{name}"))
        });
        object || m.category == INVASION && m.flag.is_some_and(|f| flags.contains(&f))
    };
    markers.iter().filter(gated).map(|m| m.id.clone()).collect()
}

fn common_enemies() -> HashMap<u32, Names> {
    #[derive(serde::Deserialize)]
    struct File {
        enemy: Vec<Enemy>,
    }
    #[derive(serde::Deserialize)]
    struct Enemy {
        models: Vec<u32>,
        ru: String,
        en: String,
    }
    let text = include_str!("../../../reference/enemies.toml");
    let file: File = toml::from_str(text).expect("enemies.toml is checked by a test");
    let names = |e: Enemy| {
        let name = names_of(&e.ru, &e.en);
        e.models.into_iter().map(move |model| (model, name.clone()))
    };
    file.enemy.into_iter().flat_map(names).collect()
}

/// Gear that drops at random from enemies placed on the maps.
fn random_drops(scene: &Scene) -> Vec<RandomDrop> {
    let tables = scene.tables;
    type Sources = BTreeMap<Names, (usize, BTreeSet<String>)>;
    let mut found: BTreeMap<Names, (Item, Sources)> = BTreeMap::new();
    for (m, map) in scene.maps.iter().enumerate() {
        for p in 0..map.file.parts.len() {
            let spot = (m, p);
            let Some(npc) = scene.npc(spot).filter(|_| scene.is_enemy(spot)) else {
                continue;
            };
            let chains = npc.lots.iter().flat_map(|&lot| tables.lots.chain(lot));
            let items: Vec<&Item> = chains.flat_map(|(_, row)| &row.random).collect();
            if items.is_empty() {
                continue;
            }
            let Some(at) = scene.place(spot) else {
                continue;
            };
            let region = scene.world.region(map.id, layer(map.id, at.dlc), at.pos);
            let common = scene.model(spot).and_then(|m| tables.common.get(&m));
            let name = common.or_else(|| scene.enemy_name(spot)).cloned();
            for item in items {
                let (_, from) = found
                    .entry(item.name.clone())
                    .or_insert_with(|| (item.clone(), Sources::new()));
                let (count, regions) = from.entry(name.clone().unwrap_or_default()).or_default();
                *count += 1;
                regions.extend(region.clone());
            }
        }
    }
    let drop = |(item, from): (Item, Sources)| {
        let mut from: Vec<_> = from.into_iter().collect();
        from.sort_by_key(|(_, (count, _))| Reverse(*count));
        let from = from.into_iter();
        RandomDrop {
            item,
            from: from
                .map(|(name, (_, regions))| Dropper { name, regions })
                .collect(),
        }
    };
    found.into_values().map(drop).collect()
}

/// Places of all lots.
fn find_sources(scene: &Scene, talks: &BTreeMap<u32, Vec<Lot>>) -> Sources {
    let tables = scene.tables;
    let mut found = Sources::default();
    let mut speakers: BTreeMap<u32, Vec<Spot>> = BTreeMap::new();
    for (m, map) in scene.maps.iter().enumerate() {
        for &(part, lot) in &map.file.treasures {
            match part.filter(|&p| p < map.file.parts.len()) {
                Some(part) => found.add(tables, (Table::Map, lot), (m, part)),
                None => found.explain(
                    tables,
                    (Table::Map, lot),
                    &format!("item without a spot in {}: disabled in the game", map.name),
                ),
            }
        }
        for (p, part) in map.file.parts.iter().enumerate() {
            let spot = (m, p);
            if part.kind == ENEMY && part.talk != 0 {
                if people::absent(&map.runs, part.entity) {
                    continue;
                }
                speakers.entry(part.talk).or_default().push(spot);
            }
            if part.kind == ASSET
                && let Some(pickup) = scene.model(spot).and_then(|id| tables.pickups.get(&id))
            {
                found.add(tables, (Table::Map, pickup.lot), spot);
            }
            let Some(npc) = scene.npc(spot) else { continue };
            for &lot in &npc.lots {
                if tables.lots.finds(lot).is_empty() {
                    continue;
                }
                if part.kind == DUMMY_ENEMY {
                    let reason = format!("enemy {} in {} is disabled", part.name, map.name);
                    found.explain(tables, lot, &reason);
                } else {
                    found.add(tables, lot, spot);
                }
            }
        }
    }
    // A character who roams the world gives the loot where you found them.
    for (lot, spots) in &mut found.spots {
        let person = spots.iter().copied().find(|&s| {
            let person = |npc: &Npc| FRIENDS.contains(&npc.team) && !npc.name.is_empty();
            scene.part(s).kind == ENEMY && scene.npc(s).is_some_and(person)
        });
        let places = scene.distinct(spots).len();
        // The Warrior Jar Shard drops if Alexander dies early. He can't be
        // attacked at the festival, and the final duel gives a different reward.
        if *lot == (Table::Map, 111700) {
            spots.retain(|&s| !matches!(scene.part(s).entity, 1051360705 | 13000700));
        } else if let Some(person) = person.filter(|_| places > MANY_PLACES) {
            let name = scene.npc(person).map_or("", |n| ru(&n.name));
            let reason = format!("loot of character \"{name}\", found in {places} places");
            found.reasons.insert(*lot, reason);
            spots.clear();
        }
    }
    found.spots.retain(|_, spots| !spots.is_empty());

    found.explain(
        tables,
        (Table::Map, FLASKS),
        "flasks are given at the start of the game",
    );
    // Scripts: only for lots that have no place yet.
    let setters = scene.setters();
    let mut scripted = Sources::default();
    for map in scene.maps {
        for run in &map.runs {
            for lot in run.lots().map(|lot| (Table::Map, lot)) {
                // The common reward script doesn't name a place. For Millicent it comes from the
                // golden sign with
                // the same condition, for the priestess from her copy at the altar.
                let source = match (run.event, run.args.as_slice()) {
                    (90005774, [won @ 7610, _, _]) => map
                        .runs
                        .iter()
                        .find(|r| r.event == 90005795 && r.args.first() == Some(won))
                        .and_then(|r| r.args.get(7))
                        .copied(),
                    (4858, _) => Some(2049390700),
                    _ => None,
                };
                if let Some(spot) = source.and_then(|e| scene.entities.get(&e)) {
                    scripted.add(tables, lot, *spot);
                    continue;
                }
                let spot = match scene.giver(run, &setters) {
                    Giver::Boss(spot) | Giver::Enemy(spot) | Giver::Object(spot) => spot,
                    Giver::Nobody => {
                        let reason =
                            format!("given by event {} in {}, no spot", run.event, map.name);
                        scripted.explain(tables, lot, &reason);
                        continue;
                    }
                };
                scripted.add(tables, lot, spot);
            }
        }
    }
    for (lot, spots) in scripted.spots {
        if !found.reasons.contains_key(&lot) {
            // The maps before and after the event both mention one script reward: it's one place.
            found.spots.entry(lot).or_insert(vec![spots[0]]);
        }
    }

    for (talk, lots) in talks {
        let places = scene.distinct(speakers.get(talk).map_or(&[][..], Vec::as_slice));
        for &lot in lots {
            let reason = match places.as_slice() {
                [] => format!("given by dialogue {talk}, its character isn't on the maps"),
                few if few.len() <= MANY_PLACES => {
                    for (lot, row) in tables.lots.chain(lot) {
                        if row.flag != 0 && !found.reasons.contains_key(&lot) {
                            found.spots.entry(lot).or_insert_with(|| few.to_vec());
                        }
                    }
                    continue;
                }
                several => {
                    let name = scene.npc(several[0]).map_or("", |n| ru(&n.name));
                    let count = several.len();
                    format!("given in dialogue by \"{name}\", found in {count} places")
                }
            };
            found.explain(tables, lot, &reason);
        }
    }
    for (lot, reason) in scripted.reasons {
        found.reasons.entry(lot).or_insert(reason);
    }
    found
}

fn ru(names: &Names) -> &str {
    tracker_core::localized(names, "ru")
}

/// The more valuable the category, the smaller the number.
fn value(category: &str, all: &Categories) -> (usize, usize) {
    let growth = GROWTH.iter().position(|c| *c == category);
    let group = all.index(category).map(|i| all.all[i].group.as_str());
    let group = VALUE.iter().position(|g| Some(*g) == group);
    (growth.unwrap_or(GROWTH.len()), group.unwrap_or(VALUE.len()))
}

fn names_of(ru: &str, en: &str) -> Names {
    [("ru", ru), ("en", en)]
        .map(|(l, n)| (l.into(), n.into()))
        .into()
}

/// Adds items and their categories to the marker.
fn give(marker: &mut Marker, things: &[&Thing]) {
    // Picture of the most valuable one; for a legendary boss, its remembrance.
    let remembrance = things
        .iter()
        .find(|t| marker.category == "legendary_boss" && t.category == "remembrance");
    if let Some(thing) = remembrance {
        marker.picture = Some(thing.picture.clone());
    } else if marker.picture.is_none() {
        marker.picture = things.first().map(|t| t.picture.clone());
    }
    for thing in things {
        // The game gives one item under one flag once, even though two lots list it.
        if !marker.items.contains(&thing.item) {
            marker.items.push(thing.item.clone());
        }
        if let Some(ash) = &thing.ash
            && !marker.items.contains(ash)
        {
            marker.items.push(ash.clone());
            if !marker.categories().any(|c| c == "ash_of_war") {
                marker.also.push("ash_of_war".into());
            }
        }
        if !marker.categories().any(|c| c == thing.category) {
            marker.also.push(thing.category.into());
        }
    }
}

/// A find: one marker per flag per place. An enemy with all its loot is one marker.
/// `known`: ready boss and invader markers, `owners`: entity -> id of such a marker.
fn lot_markers(
    scene: &Scene,
    sources: Sources,
    known: Vec<Marker>,
    owners: &BTreeMap<u32, String>,
) -> Items {
    let lots = &scene.tables.lots;
    let all = Categories::builtin();
    let mut items = Items {
        data: MarkerData {
            markers: known,
            ..Default::default()
        },
        balance: vec![],
        skipped: vec![],
    };
    let markers = &mut items.data.markers;
    let known: HashMap<String, usize> = markers
        .iter()
        .enumerate()
        .map(|(i, m)| (m.id.clone(), i))
        .collect();
    // Flag -> object -> lots: the armor from one enemy is one find.
    let mut finds: BTreeMap<u32, BTreeMap<Spot, Vec<Lot>>> = BTreeMap::new();
    for (lot, spots) in &sources.spots {
        let row = &lots.0[lot];
        for &spot in spots.iter().filter(|_| row.thing.is_some()) {
            let here = finds.entry(row.flag).or_default().entry(spot).or_default();
            if !here.contains(lot) {
                here.push(*lot);
            }
        }
    }
    let things = |here: &[Lot]| -> Vec<&Thing> {
        let mut things: Vec<&Thing> = here
            .iter()
            .filter_map(|l| lots.0[l].thing.as_ref())
            .collect();
        things.sort_by_key(|t| value(t.category, &all));
        things
    };
    let mut placed: HashSet<Lot> = HashSet::new();
    let mut by_flag: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut enemies: BTreeMap<Spot, Vec<Lot>> = BTreeMap::new();
    for (flag, places) in &finds {
        let spots: Vec<Spot> = places.keys().copied().collect();
        let until = scene.until(&spots);
        for spot in scene.distinct(&spots) {
            let here = &places[&spot];
            let owner = owners.get(&scene.part(spot).entity);
            if let Some(&i) = owner.and_then(|id| known.get(id)) {
                give(&mut markers[i], &things(here));
                by_flag
                    .entry(*flag)
                    .or_default()
                    .push(markers[i].id.clone());
                placed.extend(here);
                continue;
            }
            if scene.is_enemy(spot) {
                enemies.entry(spot).or_default().extend(here);
                continue;
            }
            let things = things(here);
            let first = things[0];
            let [map, object] = scene.object(spot);
            let id = format!("lot:{}:{map}:{object}", here[0].1);
            let Some(mut marker) = scene.marker(id, first.category, first.item.name.clone(), spot)
            else {
                continue;
            };
            marker.flag = Some(*flag);
            marker.until.clone_from(&until);
            give(&mut marker, &things);
            if scene.is_scarab(spot) {
                marker.note = names_of("Падает со скарабея", "Dropped by a scarab");
            }
            if let Some((_, ru, en)) = HINTS.iter().find(|(f, ..)| f == flag) {
                marker.note = names_of(ru, en);
            }
            by_flag.entry(*flag).or_default().push(marker.id.clone());
            placed.extend(here);
            markers.push(marker);
        }
    }
    for (spot, here) in enemies {
        let things = things(&here);
        let first = things[0];
        let [map, object] = scene.object(spot);
        let id = format!("enemy:{map}:{object}");
        let name = scene.enemy_name(spot);
        let growth = GROWTH.contains(&first.category);
        let (category, title) = if growth {
            (first.category, first.item.name.clone())
        } else {
            let unnamed = || names_of("Уникальный враг", "Unique Enemy");
            (UNIQUE, name.cloned().unwrap_or_else(unnamed))
        };
        let Some(mut marker) = scene.marker(id, category, title, spot) else {
            continue;
        };
        if growth {
            marker.also.push(UNIQUE.into());
            marker.note = match name {
                Some(name) => names_of(
                    &format!("Падает с врага: {}", ru(name)),
                    &format!("Dropped by: {}", tracker_core::localized(name, "en")),
                ),
                None => names_of("Падает с врага", "Dropped by an enemy"),
            };
        }
        // An enemy gives all its loot at once, so the flag of the most valuable is enough.
        let main = here.iter().find(|l| {
            let thing = lots.0[*l].thing.as_ref();
            thing.is_some_and(|t| std::ptr::eq(t, first))
        });
        marker.flag = main.map(|l| lots.0[l].flag);
        marker.until = scene.until(&[spot]);
        give(&mut marker, &things);
        for lot in &here {
            let ids = by_flag.entry(lots.0[lot].flag).or_default();
            if !ids.contains(&marker.id) {
                ids.push(marker.id.clone());
            }
        }
        placed.extend(&here);
        markers.push(marker);
    }
    // Ids of the two lot tables and object names are independent, so repeats are possible.
    let mut seen = HashSet::new();
    for marker in markers.iter_mut() {
        if !seen.insert(marker.id.clone()) {
            marker.id += &format!(":{}", marker.flag.unwrap_or_default());
        }
    }
    let mut reasons: BTreeMap<u32, String> = BTreeMap::new();

    for (lot, row) in lots
        .0
        .iter()
        .filter(|(l, r)| r.flag != 0 && !placed.contains(*l))
    {
        let reason = if let Some(ids) = by_flag.get(&row.flag) {
            format!("same flag as marker {}", ids[0])
        } else if row.thing.is_none() {
            "the lot has no named item".to_string()
        } else if let Some(spot) = sources.spots.get(lot).and_then(|s| s.first()) {
            format!("no path from {} to a layer", scene.maps[spot.0].name)
        } else if let Some(reason) = sources.reasons.get(lot) {
            reason.clone()
        } else {
            "nothing references the lot".to_string()
        };
        let table = match lot.0 {
            Table::Map => "map",
            Table::Enemy => "enemy",
        };
        let name = row.thing.as_ref().map_or("", |t| ru(&t.item.name));
        let title = format!("ItemLotParam_{table} {} {name}", lot.1);
        reasons.entry(row.flag).or_insert_with(|| reason.clone());
        items.skipped.push((title, reason));
    }
    items.balance = balance(lots, &scene.tables.sold, &by_flag, &reasons, &all);
    items
}

/// Invasions and named enemies: the common event gets the victory flag and the entity.
fn invasion(args: &[u32]) -> Option<(u32, u32)> {
    match *args {
        [_, INVADER_EVENT, flag, _, _, entity, ..] | [_, RED_SIGN_EVENT, flag, entity, ..] => {
            (flag != 0).then_some((flag, entity))
        }
        _ => None,
    }
}

/// Markers, and entity -> marker id.
fn invaders(scene: &Scene) -> (Vec<Marker>, BTreeMap<u32, String>) {
    let mut seen = HashSet::new();
    let runs = scene.maps.iter().flat_map(|m| &m.runs);
    let common = runs
        .flat_map(|run| run.all((2000, 0)).chain(run.all((2000, 6))))
        .filter_map(invasion)
        .filter(|(flag, _)| seen.insert(*flag))
        .map(|(flag, entity)| (flag, flag, entity));
    let own = OWN_INVASIONS.map(|(entity, flag)| (entity, flag, entity));
    common
        .chain(own)
        .filter_map(|(id, flag, entity)| {
            let spot = *scene.entities.get(&entity)?;
            let name = scene.npc(spot)?.name.clone();
            let mut marker = scene.marker(format!("invasion:{id}"), INVASION, name, spot)?;
            marker.flag = Some(flag);
            marker.until = scene.until(&[spot]);
            Some((marker, entity))
        })
        .filter(|(m, _)| !m.name.is_empty())
        .map(|(m, entity)| (m.clone(), (entity, m.id)))
        .unzip()
}

/// Scarabs that only refill flasks and respawn. Ones with one-time loot are ordinary lots.
fn flask_scarabs(
    scene: &Scene,
    with_lots: &HashSet<Spot>,
    skipped: &mut Vec<(String, String)>,
) -> Vec<Marker> {
    let mut kinds: BTreeMap<Option<&str>, Vec<Spot>> = BTreeMap::new();
    for (m, map) in scene.maps.iter().enumerate() {
        for spot in (0..map.file.parts.len()).map(|p| (m, p)) {
            if scene.is_scarab(spot) && !with_lots.contains(&spot) {
                let kind = scene.npc(spot).and_then(|npc| npc.refill);
                kinds.entry(kind).or_default().push(spot);
            }
        }
    }
    let mut markers = vec![];
    for (kind, spots) in kinds {
        for spot in scene.distinct(&spots) {
            let [map, object] = scene.object(spot);
            let Some(category) = kind else {
                let reason = "scarab with no loot and no flask charges";
                // `_1x`: the same tile after the event, its scarabs are already counted.
                if map.get(10..11) == Some("0") {
                    skipped.push((format!("{map} {object}"), reason.into()));
                }
                continue;
            };
            let name = match category {
                "crimson_scarab" => names_of("Багровый скарабей", "Crimson Scarab"),
                _ => names_of("Лазурный скарабей", "Cerulean Scarab"),
            };
            let id = format!("scarab:{map}:{object}");
            markers.extend(scene.marker(id, category, name, spot));
        }
    }
    markers
}

/// Upgrade material check: how many the game files hold and how many reached markers.
/// One flag is one find, however many places and lots it has.
fn balance(
    lots: &Lots,
    sold: &BTreeMap<u32, &str>,
    by_flag: &BTreeMap<u32, Vec<String>>,
    reasons: &BTreeMap<u32, String>,
    all: &Categories,
) -> Vec<String> {
    let mut lines = vec![];
    for category in GROWTH {
        let mut finds: BTreeMap<u32, (u32, &Names)> = BTreeMap::new();
        for row in lots.0.values().filter(|r| r.flag != 0) {
            if let Some(thing) = row.thing.as_ref().filter(|t| t.category == category) {
                let entry = finds.entry(row.flag).or_insert((0, &thing.item.name));
                entry.0 = entry.0.max(thing.item.count);
            }
        }
        let sum = |shown: bool| -> u32 {
            let part = finds
                .iter()
                .filter(|(f, _)| by_flag.contains_key(f) == shown);
            part.map(|(_, (count, _))| count).sum()
        };
        let expected = all.index(category).map_or(0, |i| all.all[i].expected);
        lines.push(format!(
            "- {category}: {} on markers, {} without a marker, reference {expected}",
            sum(true),
            sum(false)
        ));
        let shops = sold.iter().filter(|(_, c)| **c == category);
        let shops: Vec<_> = shops.map(|(flag, _)| flag.to_string()).collect();
        if !shops.is_empty() {
            lines.push(format!(
                "  - sold by merchants, flags: {}",
                shops.join(", ")
            ));
        }
        // Reason or number of places -> finds.
        let mut remarks: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (flag, (count, name)) in &finds {
            let remark = match by_flag.get(flag).map_or(0, Vec::len) {
                0 => match reasons.get(flag) {
                    Some(reason) => format!("no marker, {reason}"),
                    None => "no marker".into(),
                },
                1 => continue,
                _ => "several spots, counted once".into(),
            };
            let find = format!("{} ×{count} (flag {flag})", ru(name));
            remarks.entry(remark).or_default().push(find);
        }
        let remarks = remarks.into_iter();
        lines.extend(remarks.map(|(remark, finds)| format!("  - {remark}: {}", finds.join(", "))));
    }
    lines
}

/// Plants and stones picked up from the ground. They have
/// no flag: the game remembers them in the object itself.
fn pickups(scene: &Scene) -> Vec<Marker> {
    let tables = scene.tables;
    let mut markers: Vec<Marker> = vec![];
    let mut plants: Vec<Marker> = vec![];
    // The nearest spot of the same kind is searched with
    // a grid: there are tens of thousands of plants.
    type Cell = (u32, bool, i64, i64);
    let mut taken: HashMap<Cell, Vec<(MapPlace, usize, bool)>> = HashMap::new();
    let mut clusters: HashMap<Cell, Vec<(MapPlace, usize)>> = HashMap::new();
    for (m, map) in scene.maps.iter().enumerate() {
        for (p, part) in map.file.parts.iter().enumerate() {
            let spot = (m, p);
            if part.kind != ASSET {
                continue;
            }
            let Some(id) = scene.model(spot) else {
                continue;
            };
            let Some(pickup) = tables.pickups.get(&id) else {
                continue;
            };
            let Some(row) = tables.lots.0.get(&(Table::Map, pickup.lot)) else {
                continue;
            };
            let (0, Some(thing), Some(at)) = (row.flag, &row.thing, scene.place(spot)) else {
                continue;
            };
            let around = |size: f64| {
                let [x, z] = [at.pos[0], at.pos[2]].map(|v| (v / size).floor() as i64);
                (-1..=1).flat_map(move |dx| (-1..=1).map(move |dz| (id, at.dlc, x + dx, z + dz)))
            };
            let own = |size: f64| around(size).nth(4).expect("middle of nine");
            let old = map.name == LEYNDELL;
            let copies: Vec<Cell> = around(SAME_PLACE).collect();
            let copy = copies.iter().find_map(|c| {
                let list = taken.get(c)?;
                list.iter().find(|(o, ..)| near(*o, at, 1.0)).copied()
            });
            if let Some((_, i, was_old)) = copy {
                // Also lies in the Ashen Capital, so not missable.
                if was_old && !old && !pickup.renewable {
                    markers[i].until = None;
                }
                continue;
            }
            let [home, object] = scene.object(spot);
            let name = thing.item.name.clone();
            if pickup.renewable {
                let near_cluster = around(PLANT_CLUSTER).find_map(|c| {
                    let list = clusters.get(&c)?;
                    list.iter()
                        .find(|(o, _)| near(*o, at, PLANT_CLUSTER))
                        .copied()
                });
                taken
                    .entry(own(SAME_PLACE))
                    .or_default()
                    .push((at, 0, false));
                if let Some((_, i)) = near_cluster {
                    plants[i].items[0].count += thing.item.count;
                    continue;
                }
                let id = format!("plant:{home}:{object}");
                if let Some(mut marker) = scene.marker(id, RENEWABLE_CATEGORY, name, spot) {
                    marker.items = vec![thing.item.clone()];
                    marker.picture = Some(thing.picture.clone());
                    marker.parent = None;
                    clusters
                        .entry(own(PLANT_CLUSTER))
                        .or_default()
                        .push((at, plants.len()));
                    plants.push(marker);
                }
            } else {
                let id = format!("gather:{home}:{object}");
                if let Some(mut marker) = scene.marker(id, thing.category, name, spot) {
                    marker.items = vec![thing.item.clone()];
                    marker.picture = Some(thing.picture.clone());
                    marker.until = scene.until(&[spot]);
                    taken
                        .entry(own(SAME_PLACE))
                        .or_default()
                        .push((at, markers.len(), old));
                    markers.push(marker);
                }
            }
        }
    }
    markers.extend(plants);
    markers
}

/// Lots present in a world tile before an event and gone after: possibly missable.
/// They have markers and go to the report for checking.
fn doubtful(scene: &Scene) -> Vec<(String, String)> {
    let lots = |map: &Map| -> BTreeSet<u32> { map.file.treasures.iter().map(|t| t.1).collect() };
    let by_name: HashMap<&str, &Map> = scene.maps.iter().map(|m| (m.name.as_str(), m)).collect();
    let mut found = vec![];
    for map in scene.maps {
        let Some((cell, version)) = map.name.rsplit_once("_1") else {
            continue;
        };
        let before = by_name.get(format!("{cell}_0{version}").as_str());
        let Some(before) = before.filter(|_| matches!(map.id.0[0], 60 | 61)) else {
            continue;
        };
        for lot in lots(before).difference(&lots(map)) {
            let row = scene.tables.lots.0.get(&(Table::Map, *lot));
            if let Some(thing) = row.filter(|r| r.flag != 0).and_then(|r| r.thing.as_ref()) {
                found.push((
                    format!("lot {lot} {}", ru(&thing.item.name)),
                    format!("in {}, not in {}", before.name, map.name),
                ));
            }
        }
    }
    found.sort_by_key(|f| Reverse(f.0.clone()));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_removable_ash_shares_the_weapon_marker() {
        let weapon = Thing {
            category: "weapon",
            picture: "blade".into(),
            item: Item {
                name: names_of("А", "A"),
                ..Default::default()
            },
            ash: Some(Item {
                name: names_of("Б", "B"),
                ..Default::default()
            }),
        };
        let mut m = marker(
            "test".into(),
            "weapon",
            Names::new(),
            tracker_core::Layer::Surface,
            MapPlace {
                dlc: false,
                pos: [0.; 3],
            },
            MapId([0; 3]),
            Some(1),
        );
        give(&mut m, &[&weapon, &weapon]);
        assert_eq!(m.items.len(), 2);
        assert_eq!(m.picture.as_deref(), Some("blade"));
        assert!(m.categories().any(|c| c == "ash_of_war"));
    }

    #[test]
    fn every_common_enemy_is_named_once() {
        let names = common_enemies();
        assert!(
            names
                .values()
                .flat_map(|n| n.values())
                .all(|n| !n.is_empty())
        );
        let text = include_str!("../../../reference/enemies.toml");
        let lines = text.lines().filter(|l| l.contains("models"));
        let models = lines.filter_map(|l| l.split(['[', ']']).nth(1));
        let listed: usize = models.map(|m| m.split(',').count()).sum();
        assert_eq!(names.len(), listed);
    }

    #[test]
    fn big_cells_are_counted_from_their_middle() {
        assert_eq!(cell("m60_42_36_00").unwrap(), (MapId([60, 42, 36]), 0.0));
        // A 1024 m tile: 11 << 2 = 44, its middle is one and a half tiles past a small one's.
        assert_eq!(cell("m60_11_13_12").unwrap(), (MapId([60, 44, 52]), 384.0));
        assert_eq!(cell("m11_05_00_00").unwrap().1, 0.0);
        assert!(cell("m1").is_err());
    }

    #[test]
    fn items_get_their_categories() {
        assert_eq!(goods_category(10010, 14, 10), "golden_seed");
        assert_eq!(goods_category(2008601, 1, 75), "map_fragment");
        assert_eq!(goods_category(20651, 2, 20), "trinas_lily");
        assert_eq!(goods_category(20652, 2, 20), "crafting_material");
        assert_eq!(goods_category(8951, 1, 80), "bell_bearing");
        assert_eq!(goods_category(900, 0, 20), "consumable");
        assert_eq!(weapon_category(69), "shield");
        assert_eq!(weapon_category(28), "weapon");
        let known = tracker_core::Categories::builtin();
        for category in categories() {
            assert!(known.index(category).is_some(), "{category}");
        }
    }

    #[test]
    fn chain_is_split_by_flags() {
        let row = |flag| Row {
            flag,
            thing: None,
            random: vec![],
        };
        let rows = [(10, 5), (11, 5), (12, 0), (13, 6), (15, 7)];
        let lots = Lots(rows.map(|(id, flag)| ((Table::Map, id), row(flag))).into());
        let finds = lots.finds((Table::Map, 10));
        assert_eq!(finds[&5], [(Table::Map, 10), (Table::Map, 11)]);
        assert_eq!(finds.keys().copied().collect::<Vec<_>>(), [5, 6]);
        assert!(lots.finds((Table::Enemy, 10)).is_empty());
    }

    #[test]
    fn most_valuable_find_comes_first() {
        let all = Categories::builtin();
        let mut found = [
            "consumable",
            "weapon",
            "smithing_stone",
            "golden_seed",
            "deathroot",
        ];
        found.sort_by_key(|c| value(c, &all));
        let best = [
            "golden_seed",
            "deathroot",
            "weapon",
            "smithing_stone",
            "consumable",
        ];
        assert_eq!(found, best);
    }

    #[test]
    fn balance_counts_pieces_and_a_flag_once() {
        let row = |flag, count| Row {
            flag,
            random: vec![],
            thing: Some(Thing {
                ash: None,
                picture: String::new(),
                category: "scadutree_fragment",
                item: Item {
                    name: names_of("Осколок", "Fragment"),
                    count,
                    ..Default::default()
                },
            }),
        };
        let rows = [
            (1, row(7, 2)),
            (5, row(7, 2)),
            (9, row(8, 1)),
            (12, row(0, 1)),
        ];
        let lots = Lots(rows.map(|(id, row)| ((Table::Map, id), row)).into());
        let by_flag = [(7, vec!["a".into(), "b".into()])].into();
        let reasons = [(8, "no spot".into())].into();
        let lines = balance(
            &lots,
            &BTreeMap::new(),
            &by_flag,
            &reasons,
            &Categories::builtin(),
        );
        assert!(lines[0].contains("2 on markers, 1 without a marker, reference 50"));
        assert!(lines[1].contains("no spot: Осколок ×1 (flag 8)"));
        assert!(lines[2].contains("counted once: Осколок ×2 (flag 7)"));
    }

    #[test]
    fn invasions_go_both_ways() {
        assert_eq!(invasion(&[0, INVADER_EVENT, 7, 1, 2, 30]), Some((7, 30)));
        assert_eq!(
            invasion(&[0, RED_SIGN_EVENT, 7603, 40, 5, 6]),
            Some((7603, 40))
        );
        assert_eq!(invasion(&[0, INVADER_EVENT, 0, 1, 2, 30]), None);
        assert_eq!(invasion(&[0, 90005795, 7605, 0, 1, 2]), None);
    }
}
