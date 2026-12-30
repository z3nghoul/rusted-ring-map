//! A character slot. Some fields have variable length,
//! so everything before the flags is read in order.

use std::collections::BTreeSet;

use crate::{BlockTable, Error, Result, reader::Reader};

pub const FLAGS_SIZE: usize = 0x1BF99F;
pub const ITEMS: usize = 0x1400;
/// From the end of the item list to the projectile list: stats, equipment, inventory, spells.
pub const BEFORE_PROJECTILES: usize =
    0x1B0 + 0xD0 + 0x58 + 0x74 + 0x58 + inventory(0xA80, 0x180) + 0x74 + 0x8C + 0x18;
/// Equipment, physick, face, storage box, gestures.
pub const BEFORE_REGIONS: usize = 0x9C + 8 + 4 + 0x12F + inventory(0x780, 0x80) + 0x100;
/// Torrent, menus, trophies, obtained items, tutorials.
pub const BEFORE_FLAGS: usize =
    0x28 + 1 + 0x40 + 12 + 0x1008 + 0x34 + 8 + 0x1B58 * 16 + 0x408 + 0x1D;
pub const LISTS_AFTER_FLAGS: usize = 5;
/// Which of these lists keeps what's collected for good. Starts with `FOEG` and a version.
const GATHERED: usize = 3;
const GATHERED_HEADER: [u8; 8] = *b"FOEG\x00\x26\x04\x21";
const GATHERED_FOREVER: u32 = 1;
/// An `AEGxxx_yyy` model number is stored in the save with this added.
const MODEL_BASE: u32 = 10_000_000;
/// Count of completed cycles (0 in the first playthrough) inside `BEFORE_FLAGS`: after Torrent, a
/// byte and the death point. The game mirrors it in flag `50 + cycle`.
pub const CYCLE: usize = 0x28 + 1 + 0x44;
const CYCLE_FLAG: u32 = 50;
/// There are eight cycle flags; the game doesn't get harder past that.
const LAST_CYCLE_FLAG: u32 = 7;
const COORDINATES: usize = 0x3D;
/// Coordinates, network, weather, time.
pub const BEFORE_STEAM_ID: usize = COORDINATES + 0xF + 4 + 0x20000 + 12 + 12 + 0x10;

const fn inventory(common: usize, key: usize) -> usize {
    4 + common * 12 + 4 + key * 12 + 8
}

/// A block's 1000 flags in bytes.
const BLOCK: usize = 125;

fn bit(block: &[u8], i: u32) -> bool {
    block[i as usize / 8] >> (7 - i % 8) & 1 == 1
}

/// One character's flag area and the things they collected for good.
pub struct Flags {
    data: Vec<u8>,
    gathered: BTreeSet<String>,
    cycle: Option<u32>,
    place: Option<Place>,
}

/// Map `mAA_BB_CC` and coordinates in it.
pub type Place = ([u8; 3], [f32; 3]);

impl Flags {
    /// Cycle number: 0 in the first playthrough, 1 in
    /// NG+. `None`: the counter disagrees with the flag.
    pub fn cycle(&self) -> Option<u32> {
        self.cycle
    }

    /// Where the character stood; `None`: the save has no position.
    pub fn place(&self) -> Option<Place> {
        self.place
    }

    /// `None`: we don't know where this block is, so there's no data.
    pub fn get(&self, table: &BlockTable, flag: u32) -> Option<bool> {
        Some(bit(self.block(table, flag / 1000)?, flag % 1000))
    }

    /// Flags that differ in `new`, with their new values.
    pub fn changes(&self, new: &Flags, table: &BlockTable) -> Vec<(u32, bool)> {
        let mut changes = vec![];
        for block in table.blocks() {
            let (Some(old), Some(new)) = (self.block(table, block), new.block(table, block)) else {
                continue;
            };
            let changed = (0..1000).filter(|&i| bit(old, i) != bit(new, i));
            changes.extend(changed.map(|i| (block * 1000 + i, bit(new, i))));
        }
        changes
    }

    /// One-time plants and stones that have no flag: `<map>:<object>`. The
    /// game only stores what was collected, so a missing entry proves nothing.
    pub fn gathered(&self) -> &BTreeSet<String> {
        &self.gathered
    }

    fn block(&self, table: &BlockTable, block: u32) -> Option<&[u8]> {
        let start = table.place(block)? as usize * BLOCK;
        self.data.get(start..start + BLOCK)
    }
}

pub fn flags(slot: &[u8], steam_id: &[u8; 8]) -> Result<Flags> {
    let version = Reader::new(slot).u32()?;
    // A slot is always the same size: you can only run past its end if the fields changed.
    match read(slot) {
        Ok((flags, gathered, cycle, place, id)) if id == *steam_id => Ok(Flags {
            place: read_place(place).ok().flatten(),
            // Block 0 sits at the very start of the flag area.
            cycle: flags
                .get(..BLOCK)
                .is_some_and(|block| bit(block, CYCLE_FLAG + cycle.min(LAST_CYCLE_FLAG)))
                .then_some(cycle),
            data: flags.to_vec(),
            // An unfamiliar list format doesn't break the
            // flags: collected things just have no data.
            gathered: read_gathered(gathered).unwrap_or_default(),
        }),
        _ => Err(Error::UnknownVersion(version)),
    }
}

/// Per-map records: map, size, object count, total objects on the map, then the objects.
fn read_gathered(list: &[u8]) -> Option<BTreeSet<String>> {
    let mut r = Reader::new(list);
    let mut gathered = BTreeSet::new();
    if r.array::<8>().ok()? != GATHERED_HEADER {
        return None;
    }
    loop {
        let [d, c, b, a] = r.array().ok()?;
        if [a, b, c, d] == [0xFF; 4] {
            return Some(gathered);
        }
        // A tile after a world event (`_1x`): same objects,
        // but the marker is named after the original.
        let d = d % 10;
        r.skip(4).ok()?;
        let count = r.u32().ok()?;
        r.skip(4).ok()?;
        for _ in 0..count {
            let (key, model) = (r.u32().ok()?, r.u32().ok()?.checked_sub(MODEL_BASE)?);
            let (instance, state) = (key >> 15, key & 0x7FFF);
            if state == GATHERED_FOREVER {
                let (group, model) = (model / 1000, model % 1000);
                gathered.insert(format!(
                    "m{a:02}_{b:02}_{c:02}_{d:02}:AEG{group:03}_{model:03}_{instance:04}"
                ));
            }
        }
    }
}

/// Character position: three coordinates, then the map number backwards. Checked against graces on
/// forty records from real saves: surface, underground, dungeons and DLC.
fn read_place(coordinates: &[u8]) -> Result<Option<Place>> {
    let mut r = Reader::new(coordinates);
    let mut pos = [0.0; 3];
    for v in &mut pos {
        *v = f32::from_le_bytes(r.array()?);
    }
    let [_, c, b, a] = r.array()?;
    let real = a != 0 && a != 0xFF && pos.iter().all(|v| v.is_finite());
    Ok(real.then_some(([a, b, c], pos)))
}

/// The slot's flags, collected object list, cycle, coordinates and SteamID.
type Parts<'a> = (&'a [u8], &'a [u8], u32, &'a [u8], [u8; 8]);

fn read(slot: &[u8]) -> Result<Parts<'_>> {
    let mut r = Reader::new(slot);
    r.skip(0x20)?;
    for _ in 0..ITEMS {
        r.skip(4)?;
        let item = r.u32()?;
        match item >> 28 {
            // Weapon
            0 if item != 0 => r.skip(13)?,
            // Armor
            1 => r.skip(8)?,
            _ => {}
        }
    }
    r.skip(BEFORE_PROJECTILES)?;
    let projectiles = r.u32()? as usize;
    r.skip(projectiles.saturating_mul(8))?;
    r.skip(BEFORE_REGIONS)?;
    let regions = r.u32()? as usize;
    r.skip(regions.saturating_mul(4))?;
    r.skip(CYCLE)?;
    let cycle = r.u32()?;
    r.skip(BEFORE_FLAGS - CYCLE - 4)?;
    let flags = r.take(FLAGS_SIZE)?;
    r.skip(1)?;
    let mut lists: [&[u8]; LISTS_AFTER_FLAGS] = [&[]; LISTS_AFTER_FLAGS];
    for list in &mut lists {
        let size = r.u32()? as usize;
        *list = r.take(size)?;
    }
    let place = r.take(COORDINATES)?;
    r.skip(BEFORE_STEAM_ID - COORDINATES)?;
    Ok((flags, lists[GATHERED], cycle, place, r.array()?))
}
