//! Flag block table: block number (`flag / 1000`) -> its place in the save, 125 bytes each.
//!
//! Low blocks have fixed places, open world blocks follow the map tile, and the rest follow their
//! row in the game's allocation lists.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use crate::{Result, archive::Game, files};

/// Kind (1: m60, 2: m61), variant, x, z.
type Cell = [u8; 4];

const LISTS: [&str; 4] = ["legacymap", "openmap", "legacymap_dlc02", "openmap_dlc02"];
/// Last digits of open world and dungeon blocks; the save has no others.
const OPEN_DIGITS: [u32; 7] = [0, 2, 4, 5, 7, 8, 9];
const ROW_DIGITS: [u32; 9] = [0, 1, 2, 3, 4, 5, 7, 8, 9];
/// How many consecutive records in the exe must match to count as the tile table.
const MIN_CELLS: usize = 100;

/// Block lists come from the game archives, the tile table from `eldenring.exe`.
pub fn run(game: &Game, output: &Path) -> Result<()> {
    let mut rows = vec![];
    for name in LISTS {
        let path = format!("/event/eventflag/{name}.eventflagalloclist.dcx");
        if name.ends_with("_dlc02") && !game.has(&path) {
            continue;
        }
        let text = String::from_utf8(game.file(&path)?)?;
        rows.extend(parse_rows(&text).map_err(|e| format!("{name}: {e}"))?);
    }
    let cells = dlc_cells(game.exe())?;
    let table = blocks(&rows, &cells);
    let path = output.join("flag_blocks.json");
    files::write(&path, serde_json::to_string(&table)?)?;
    Ok(())
}

/// Line `row,mAA_BB_CC_DD,variant` -> row number and the start of its block numbers.
fn parse_rows(text: &str) -> Result<Vec<(u32, u32)>> {
    let mut rows = vec![];
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let row = (|| {
            let mut fields = line.split(',');
            let row = fields.next()?.parse().ok()?;
            let mut map = fields.next()?.strip_prefix('m')?.split('_');
            let mut part = || map.next()?.parse::<u32>().ok();
            let (area, block, cell) = (part()?, part()?, part()?);
            let variant: u32 = fields.next()?.parse().ok()?;
            let base = match area {
                60 | 61 => open_base(area - 59, variant, block, cell),
                _ => (area * 100 + block) * 10,
            };
            Some((row, base))
        })();
        rows.push(row.ok_or_else(|| format!("unknown row \"{line}\""))?);
    }
    Ok(rows)
}

fn open_base(kind: u32, variant: u32, x: u32, z: u32) -> u32 {
    (((kind * 10 + variant) * 100 + x) * 100 + z) * 10
}

/// Pairs "m60 tile -> DLC tile that took its place". Found by the record layout: the address moves
/// with every game version.
fn dlc_cells(exe: &[u8]) -> Result<Vec<(Cell, Option<Cell>)>> {
    let mut best = vec![];
    let mut at = 0;
    while at + 16 <= exe.len() {
        let run: Vec<_> = exe[at..]
            .as_chunks::<16>()
            .0
            .iter()
            .map_while(pair)
            .collect();
        at += if run.is_empty() { 4 } else { run.len() * 16 };
        if run.len() > best.len() {
            best = run;
        }
    }
    if best.len() < MIN_CELLS {
        return Err("no table of expansion cells in eldenring.exe".into());
    }
    Ok(best)
}

fn pair(record: &[u8; 16]) -> Option<(Cell, Option<Cell>)> {
    let half = |at: usize, wanted: u8| {
        let cell: Cell = record[at..at + 4].try_into().ok()?;
        let key = u32::from_le_bytes(record[at + 4..at + 8].try_into().ok()?);
        let [kind, variant, x, z] = cell.map(u32::from);
        let valid = cell[0] == wanted && key == z + 100 * (x + 100 * (variant + 10 * kind));
        valid.then_some(cell)
    };
    let place = half(0, 1)?;
    match half(8, 2) {
        Some(cell) => Some((place, Some(cell))),
        // A place reserved for the DLC but unused.
        None => (record[8..16] == [0; 8]).then_some((place, None)),
    }
}

fn blocks(rows: &[(u32, u32)], cells: &[(Cell, Option<Cell>)]) -> BTreeMap<u32, u32> {
    let mut table = BTreeMap::new();
    table.extend((0..10).map(|b| (b, b)));
    table.extend((60..100).map(|b| (b, b - 50)));
    table.extend((10..100).map(|b| (b * 10, b + 40)));

    let reserved: HashMap<Cell, Option<Cell>> = cells.iter().copied().collect();
    for x in 24..=62 {
        for z in 25..=64 {
            let cell = match reserved.get(&[1, 0, x, z]) {
                Some(Some(dlc)) => *dlc,
                Some(None) => continue,
                None => [1, 0, x, z],
            };
            let [kind, variant, cx, cz] = cell.map(u32::from);
            let base = open_base(kind, variant, cx, cz);
            let start = (u32::from(x) * 40 + u32::from(z) - 965) * 7;
            table.extend(
                (start..)
                    .zip(OPEN_DIGITS)
                    .map(|(place, k)| (base + k, place)),
            );
        }
    }
    for &(row, base) in rows {
        for (place, k) in (11067 + row * 9..).zip(ROW_DIGITS) {
            // m60_42_33 is listed twice; the game uses the first row.
            table.entry(base + k).or_insert(place);
        }
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    fn half([kind, variant, x, z]: Cell) -> [u8; 8] {
        let key =
            u32::from(z) + 100 * (u32::from(x) + 100 * (u32::from(variant) + 10 * u32::from(kind)));
        let mut out = [kind, variant, x, z, 0, 0, 0, 0];
        out[4..].copy_from_slice(&key.to_le_bytes());
        out
    }

    #[test]
    fn formulas_match_known_blocks() {
        let text = "\r\n0,m10_00_00_00,0\r\n4,m11_00_00_00,0\r\n150,m20_00_00_00,0\r\n\
                    204,m60_42_33_00,2\r\n206,m60_42_33_00,2\r\n350,m61_53_46_00,2\r\n";
        let rows = parse_rows(text).unwrap();
        let table = blocks(
            &rows,
            &[
                ([1, 0, 24, 25], Some([2, 0, 41, 45])),
                ([1, 0, 62, 28], None),
            ],
        );
        for (block, place) in [
            (6, Some(6)),
            (71, Some(21)),
            (500, Some(90)),
            (505, None),
            (10_000, Some(11067)),
            (10_006, None),
            (11_009, Some(11067 + 4 * 9 + 8)),
            (20_007, Some(11067 + 150 * 9 + 6)),
            (1_042_360, Some((42 * 40 - 965 + 36) * 7)),
            (1_042_369, Some((42 * 40 - 965 + 36) * 7 + 6)),
            (1_042_361, None),
            (1_242_330, Some(12_903)),
            (2_253_460, Some(11067 + 350 * 9)),
            // A DLC tile took the place of m60_24_25, and m60_24_25 itself has none.
            (2_041_452, Some(141)),
            (1_024_252, None),
            (1_062_280, None),
        ] {
            assert_eq!(table.get(&block).copied(), place, "{block}");
        }
        let places: std::collections::BTreeSet<_> = table.values().collect();
        let twice = ROW_DIGITS.len(); // the repeated m60_42_33 isn't added
        assert_eq!(places.len(), table.len(), "two blocks in one place");
        assert_eq!(
            rows.len() * twice - twice,
            table
                .keys()
                .filter(|b| {
                    (10_000..1_000_000).contains(*b)
                        || (1_100_000..2_000_000).contains(*b)
                        || **b >= 2_100_000
                })
                .count()
        );
        assert!(parse_rows("5,x10_00").is_err());
    }

    #[test]
    fn cell_table_is_found_with_the_right_alignment() {
        let mut exe = vec![0xCC; 44];
        for i in 0..150u8 {
            exe.extend(half([1, 0, 24 + i / 40, 25 + i % 40]));
            if i < 120 {
                exe.extend(half([2, 0, 40 + i / 40, i % 40]));
            } else {
                exe.extend([0; 8]);
            }
        }
        exe.extend([0; 30]);
        let cells = dlc_cells(&exe).unwrap();
        assert_eq!(cells.len(), 150);
        assert_eq!(cells[0], ([1, 0, 24, 25], Some([2, 0, 40, 0])));
        assert_eq!(cells[149].1, None);
        assert!(dlc_cells(&exe[..500]).is_err());
        assert!(dlc_cells(&[]).is_err());
    }
}
