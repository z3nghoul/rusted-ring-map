//! Map pictures: `71_maptile` -> `tiles/<layer>/<level>/<x>_<y>.webp`.
//!
//! The game has several variants of each tile, one bit per map fragment
//! found. The "everything found" variant is listed in `71_maptile.mtmskbnd`.
//! The others go to `<x>_<y>.fog.webp` next to it, see `tracker_core::fog`.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use image::{
    RgbaImage,
    imageops::{self, FilterType::Lanczos3},
};
use rayon::prelude::*;
use tracker_core::{
    Layer, Marker, MarkerData, PICTURE_FILES,
    fog::{self, CELLS, Cell, Cells, EMPTY, Piece, SAME},
    map::{MAX_TILE_LEVEL, TILE_PX, TILES, TileId},
    world,
};

use crate::{Result, Step, archive::Game, bail, bytes::Bytes, files, formats, icons, pictures};

/// Map id in the game files, the app's layer and the `WorldMapPieceParam` row of its first bit.
const MAPS: [(&str, Layer, Step, u32); 3] = [
    ("M00", Layer::Surface, Step::Surface, 0),
    ("M01", Layer::Underground, Step::Underground, 100),
    ("M10", Layer::Dlc, Step::Dlc, 1000),
];

type Tiles = HashMap<(u32, u32), RgbaImage>;
/// Cell -> its incomplete variants in the order of `Cell::masks`.
type Covers = HashMap<(u32, u32), Vec<RgbaImage>>;

/// Roundtable Hold isn't on the tiles: the game puts this interface picture over them.
const HUB: &str = "menu/FL_Hub";
/// Lies in the middle of the Hold, and the Hold appears on the map with it.
const HUB_GRACE: &str = "grace:111000";
/// Side of the picture in layer units: its disc covers every marker of the Hold.
const HUB_SIDE: u32 = 880;
/// Not one of the game's bits: it has 21.
const HUB_BIT: u8 = 31;

/// Also tells every marker which pieces uncover it.
pub fn extract(
    game: &Game,
    out: &Path,
    data: &mut MarkerData,
    step: &(dyn Fn(Step) + Sync),
) -> Result<()> {
    let header = game.file("/menu/71_maptile.tpfbhd")?;
    let files = formats::container(&header)?;
    let masks = game.file("/menu/71_maptile.mtmskbnd.dcx")?;
    data.pieces = pieces(game, data)?;
    let hub = data.markers.iter().find(|m| m.id == HUB_GRACE);
    let hub = hub.map(|m| [m.pos[0], m.pos[2]].map(|c| c as u32 - HUB_SIDE / 2));
    for (map, layer, now, _) in MAPS {
        if now == Step::Dlc && !game.dlc {
            continue;
        }
        step(now);
        let masks = read_masks(formats::find(&masks, &format!("{map}.mtmsk"))?)?;
        // Tile position -> variants: mask and file.
        let mut variants: HashMap<(u32, u32), BTreeMap<u32, &formats::Packed>> = HashMap::new();
        for file in &files {
            if let Some((x, y, mask)) = parse_name(&file.name, map) {
                variants.entry((x, y)).or_default().insert(mask, file);
            }
        }
        if variants.len() != (TILES * TILES) as usize {
            bail!(
                "{map}: {} tiles instead of {}",
                variants.len(),
                TILES * TILES
            );
        }
        let known = fog::found(&data.pieces, layer, |_| true);
        let read = |file: &formats::Packed| {
            let data = game.part("/menu/71_maptile.tpfbdt", file.offset, file.size)?;
            let mut image = decode(&game.unpack(data)?)?;
            clean_alpha(&mut image, layer == Layer::Underground);
            Ok(image)
        };
        let read = variants
            .into_par_iter()
            .map(|((x, y), variants)| {
                let mask = masks.get(&(x * 100 + y)).copied().unwrap_or(0);
                let Some(file) = variants.get(&mask) else {
                    bail!("{map} {x} {y}: no variant {mask:08x}");
                };
                // Bits no fragment opens don't change the picture.
                let full = mask & known;
                let masks = incomplete(full, &data.pieces, layer);
                let covers = masks.iter().map(|mask| match variants.get(mask) {
                    Some(file) => read(file),
                    None => bail!("{map} {x} {y}: no variant {mask:08x}"),
                });
                let covers = covers.collect::<Result<Vec<_>>>()?;
                // The game numbers rows from bottom to top.
                Ok((
                    (x, TILES - 1 - y),
                    (read(file)?, Cell { full, masks }, covers),
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let (mut tiles, mut cells, mut covers) = (Tiles::new(), BTreeMap::new(), Covers::new());
        for (place, (whole, cell, own)) in read {
            tiles.insert(place, whole);
            if cell.full != 0 {
                cells.insert(place, cell);
                covers.insert(place, own);
            }
        }
        // Pasted into the most detailed level; the others get it through downscaling.
        if let Some(at) = hub.filter(|_| layer == Layer::Surface) {
            let hub = icons::sprite(game, HUB)?;
            let hub = imageops::resize(&hub, HUB_SIDE, HUB_SIDE, Lanczos3);
            hide_hub(&tiles, &mut cells, &mut covers, at);
            paste(&mut tiles, &hub, at);
            for (place, covers) in &mut covers {
                for (mask, cover) in cells[place].masks.iter().zip(covers) {
                    if mask >> HUB_BIT & 1 == 1 {
                        paste_into(*place, cover, &hub, at);
                    }
                }
            }
        }
        // People of the Hold stand on its disc, and a fragment shows the way on covered ground.
        let hold = world::HUB.to_string();
        let covered = |m: &Marker| {
            m.layer == layer && m.map != hold && !m.categories().any(|c| c == "map_fragment")
        };
        for marker in data.markers.iter_mut().filter(|m| covered(m)) {
            let [x, y] = [marker.pos[0], marker.pos[2]].map(|v| v.max(0.0) as u32);
            let place = (x / TILE_PX, y / TILE_PX);
            if let (Some(cell), Some(covers)) = (cells.get(&place), covers.get(&place)) {
                let at = [x % TILE_PX, y % TILE_PX];
                marker.fog = uncovered_by(cell, covers, &tiles[&place], at);
            }
        }

        let folder = out.join("tiles").join(layer.folder());
        let cells = Cells(
            cells
                .into_iter()
                .map(|((x, y), cell)| (Cells::id(x, y), cell))
                .collect(),
        );
        for level in (0..=MAX_TILE_LEVEL).rev() {
            if level < MAX_TILE_LEVEL {
                tiles = halve(&tiles);
                covers
                    .par_iter_mut()
                    .for_each(|(_, covers)| covers.iter_mut().for_each(|c| *c = shrink(c)));
            }
            tiles.retain(|_, image| image.pixels().any(|p| p[3] != 0));
            let folder = folder.join(level.to_string());
            files::create_folder(&folder)?;
            tiles.par_iter().try_for_each(|(&(x, y), image)| {
                let tile = TileId { level, x, y };
                if let Some(cover) = cover_file(tile, image, &cells, &covers) {
                    let name = format!("{x}_{y}.fog.{PICTURE_FILES}");
                    pictures::save(&folder.join(name), &cover)?;
                }
                pictures::save(&folder.join(format!("{x}_{y}.{PICTURE_FILES}")), image)
            })?;
        }
        files::write(&folder.join(CELLS), serde_json::to_string(&cells)?)?;
    }
    Ok(())
}

/// Bits of the map pictures and the fragments each needs. A fragment sets its own flag; flags of
/// the sea between lands are set by a common event once all fragments around are found.
fn pieces(game: &Game, data: &MarkerData) -> Result<Vec<Piece>> {
    /// Common event: a flag to set, then the flags it waits for.
    const WHEN_ALL: u32 = 1630;
    let params = game.regulation()?;
    let rows = formats::rows(formats::find(&params, "\\WorldMapPieceParam.param")?)?;
    let script = game.file("/event/common.emevd.dcx")?;
    let mut joint: HashMap<u32, Vec<u32>> = HashMap::new();
    for call in formats::instructions(&script)? {
        let words = call.args.0.as_chunks::<4>().0;
        let words: Vec<u32> = words.iter().map(|w| u32::from_le_bytes(*w)).collect();
        if let ((2000, 0), [_, WHEN_ALL, flag, needs @ ..]) = (call.code, words.as_slice()) {
            joint.insert(*flag, needs.iter().copied().filter(|f| *f != 0).collect());
        }
    }
    let fragment = |flag: u32| {
        let of_flag =
            |m: &&Marker| m.flag == Some(flag) && m.categories().any(|c| c == "map_fragment");
        data.markers.iter().find(of_flag).map(|m| m.id.clone())
    };
    let mut pieces = vec![];
    for (id, row) in rows {
        let map = MAPS.iter().rev().find(|map| id >= map.3);
        let Some((bit, layer)) = map.map(|map| (id - map.3, map.1)) else {
            continue;
        };
        let flag = row.u32(4)?;
        let flags = joint.get(&flag).cloned().unwrap_or(vec![flag]);
        // The rest are never found in the game: one reserved bit and places not drawn on tiles.
        if let (..u32::BITS, Some(needs)) = (bit, flags.into_iter().map(fragment).collect()) {
            pieces.push(Piece {
                layer,
                bit: bit as u8,
                needs,
            });
        }
    }
    if data.markers.iter().any(|m| m.id == HUB_GRACE) {
        pieces.push(Piece {
            layer: Layer::Surface,
            bit: HUB_BIT,
            needs: vec![HUB_GRACE.into()],
        });
    }
    Ok(pieces)
}

/// Every set of a tile's pieces short of all, except impossible ones: a joint piece comes only
/// with all of its fragments.
fn incomplete(full: u32, pieces: &[Piece], layer: Layer) -> Vec<u32> {
    let own: Vec<&Piece> = pieces.iter().filter(|p| p.layer == layer).collect();
    let possible = |set: u32| {
        let has = |bit: u8| set >> bit & 1 == 1;
        // Is this fragment known to be missing?
        let missing = |id: &String| {
            own.iter().any(|p| {
                p.needs.len() == 1 && p.needs[0] == *id && full >> p.bit & 1 == 1 && !has(p.bit)
            })
        };
        own.iter()
            .all(|p| !has(p.bit) || p.needs.len() == 1 || !p.needs.iter().any(missing))
    };
    let mut sets = vec![];
    // All subsets of `full`, from the largest.
    let mut set = full;
    while set != 0 {
        set = (set - 1) & full;
        if possible(set) {
            sets.push(set);
        }
    }
    sets
}

/// Adds the Hold's own bit to the cells under it: before the first visit it isn't on the map.
fn hide_hub(
    tiles: &Tiles,
    cells: &mut BTreeMap<(u32, u32), Cell>,
    covers: &mut Covers,
    at: [u32; 2],
) {
    for (&place, whole) in tiles {
        let under =
            |tile: u32, at: u32| tile * TILE_PX < at + HUB_SIDE && (tile + 1) * TILE_PX > at;
        if !under(place.0, at[0]) || !under(place.1, at[1]) {
            continue;
        }
        let cell = cells.entry(place).or_insert(Cell {
            full: 0,
            masks: vec![],
        });
        let covers = covers.entry(place).or_default();
        let without: Vec<u32> = cell.masks.clone();
        let with = without.iter().map(|mask| mask | 1 << HUB_BIT);
        cell.masks = with.chain([cell.full]).chain(without.clone()).collect();
        cell.full |= 1 << HUB_BIT;
        let without = covers.clone();
        covers.push(whole.clone());
        covers.extend(without);
    }
}

/// The smallest sets of pieces with which the picture around the point is the same as on the whole
/// map. Empty if it always is.
fn uncovered_by(cell: &Cell, covers: &[RgbaImage], whole: &RgbaImage, at: [u32; 2]) -> Vec<u32> {
    /// Half of the square that is compared: about the size of a marker.
    const AROUND: u32 = 12;
    /// Average difference in a colour below this is the same picture.
    const NOISE: u32 = 3;
    let [xs, ys] = at.map(|v| v.saturating_sub(AROUND)..(v + AROUND).min(TILE_PX));
    let points = || ys.clone().flat_map(|y| xs.clone().map(move |x| (x, y)));
    let difference = |cover: &RgbaImage| -> u32 {
        let of = |(x, y)| {
            let (a, b) = (cover.get_pixel(x, y).0, whole.get_pixel(x, y).0);
            a.iter()
                .zip(b)
                .map(|(a, b)| u32::from(a.abs_diff(b)))
                .sum::<u32>()
        };
        points().map(of).sum()
    };
    // The last one has no pieces at all. Some land is nearly as dark as its cover, so what counts
    // is which of the two a variant is closer to.
    let covered = covers.last().map_or(0, difference);
    if covered < NOISE * 4 * points().count() as u32 {
        return vec![];
    }
    let same = |cover: &RgbaImage| difference(cover) * 2 < covered;
    // The Hold's disc over the ground isn't a cover.
    let ground = |mask: u32| mask & !(1 << HUB_BIT);
    let shown = cell.masks.iter().zip(covers).filter(|(_, c)| same(c));
    let mut sets: Vec<u32> = shown.map(|(mask, _)| ground(*mask)).collect();
    sets.push(ground(cell.full));
    sets.sort_by_key(|set| (set.count_ones(), *set));
    let mut smallest: Vec<u32> = vec![];
    for set in sets {
        if !smallest.iter().any(|small| small & !set == 0) {
            smallest.push(set);
        }
    }
    smallest.retain(|set| *set != 0);
    smallest
}

/// All incomplete variants of the cells in a tile; `None` if nothing there changes.
fn cover_file(
    tile: TileId,
    whole: &RgbaImage,
    cells: &Cells,
    covers: &Covers,
) -> Option<RgbaImage> {
    let side = Cells::side(tile.level);
    let across = TILE_PX / side;
    let count: usize = cells.of(tile).map(|(_, cell)| cell.masks.len()).sum();
    let rows = (count as u32).div_ceil(across);
    if rows == 0 {
        return None;
    }
    let mut file = RgbaImage::new(TILE_PX, rows * side);
    let squares = cells.of(tile).flat_map(|([x, y], _)| {
        let place = (tile.x * across + x / side, tile.y * across + y / side);
        covers[&place].iter().map(move |cover| ([x, y], cover))
    });
    for (i, ([x, y], cover)) in squares.enumerate() {
        let i = i as u32;
        for (px, py, pixel) in cover.enumerate_pixels() {
            let same = whole.get_pixel(x + px, y + py) == pixel;
            let saved = match pixel.0 {
                _ if same => SAME,
                [.., 0] => EMPTY,
                _ => pixel.0,
            };
            file.put_pixel(i % across * side + px, i / across * side + py, saved.into());
        }
    }
    Some(file)
}

/// Draws a picture over the most detailed tiles; `at` is its top left corner.
fn paste(tiles: &mut Tiles, picture: &RgbaImage, at: [u32; 2]) {
    for (&place, tile) in tiles.iter_mut() {
        paste_into(place, tile, picture, at);
    }
}

fn paste_into((x, y): (u32, u32), tile: &mut RgbaImage, picture: &RgbaImage, at: [u32; 2]) {
    let [left, top] =
        [(x, at[0]), (y, at[1])].map(|(tile, at)| i64::from(at) - i64::from(tile * TILE_PX));
    imageops::overlay(tile, picture, left, top);
}

/// `..\MENU_MapTile_M00_L0_<x>_<y>_<mask>.tpf.dcx` of the most detailed level.
fn parse_name(name: &str, map: &str) -> Option<(u32, u32, u32)> {
    let (_, rest) = name.split_once(&format!("MENU_MapTile_{map}_L0_"))?;
    let mut parts = rest.split(['_', '.']);
    let x = parts.next()?.parse().ok()?;
    let y = parts.next()?.parse().ok()?;
    let mask = u32::from_str_radix(parts.next()?, 16).ok()?;
    Some((x, y, mask))
}

/// `level * 10000 + x * 100 + y` -> mask of the fully revealed map.
fn read_masks(xml: &[u8]) -> Result<HashMap<u32, u32>> {
    let attribute = |tag: &str, name: &str| -> Option<u32> {
        let (_, value) = tag.split_once(&format!(" {name}=\""))?;
        value.split('"').next()?.parse().ok()
    };
    let text = std::str::from_utf8(xml)?;
    let masks: Option<HashMap<_, _>> = text
        .split("<MapTileMask ")
        .skip(1)
        .map(|tag| {
            let tag = format!(" {tag}");
            Some((attribute(&tag, "id")?, attribute(&tag, "mask")?))
        })
        .collect();
    masks.ok_or_else(|| "unknown entry in the mask list".into())
}

/// Picture from a `TPF`: one 256x256 texture.
fn decode(tpf: &[u8]) -> Result<RgbaImage> {
    let bytes = Bytes(tpf);
    let dds = bytes.slice(bytes.u32(0x10)? as usize, bytes.u32(0x14)? as usize)?;
    let image = pictures::decode(dds)?;
    if image.dimensions() != (TILE_PX, TILE_PX) {
        bail!("unexpected tile size: {:?}", image.dimensions());
    }
    Ok(image)
}

/// Alpha in the game files means nothing: a solid map with compression noise. The underground has
/// flat black around the caves, and the surface must show through it.
fn clean_alpha(image: &mut RgbaImage, black_is_empty: bool) {
    /// Compression leaves at most this on black; the caves themselves are noticeably lighter.
    const BLACK: u8 = 3;
    for pixel in image.pixels_mut() {
        let empty = black_is_empty && pixel.0[..3].iter().all(|c| *c <= BLACK);
        *pixel = if empty {
            [0; 4].into()
        } else {
            [pixel[0], pixel[1], pixel[2], 255].into()
        };
    }
}

/// A level twice as coarse: four tiles into one.
fn halve(finer: &Tiles) -> Tiles {
    let mut places: Vec<_> = finer.keys().map(|(x, y)| (x / 2, y / 2)).collect();
    places.sort();
    places.dedup();
    let halve = |(x, y): (u32, u32)| {
        let image = RgbaImage::from_fn(TILE_PX, TILE_PX, |px, py| {
            let tile = (x * 2 + px * 2 / TILE_PX, y * 2 + py * 2 / TILE_PX);
            let (px, py) = (px * 2 % TILE_PX, py * 2 % TILE_PX);
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                finer
                    .get(&tile)
                    .map_or([0; 4], |t| t.get_pixel(px + dx, py + dy).0)
            });
            average(four).into()
        });
        ((x, y), image)
    };
    places.into_par_iter().map(halve).collect()
}

/// One picture twice as coarse.
fn shrink(image: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(image.width() / 2, image.height() / 2, |x, y| {
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)];
        average(four.map(|(dx, dy)| image.get_pixel(x * 2 + dx, y * 2 + dy).0)).into()
    })
}

/// Transparent pixels must not bleed their colour.
fn average(four: [[u8; 4]; 4]) -> [u8; 4] {
    let alpha: u32 = four.iter().map(|p| u32::from(p[3])).sum();
    let channel = |i: usize| {
        let sum: u32 = four.iter().map(|p| u32::from(p[i]) * u32::from(p[3])).sum();
        (sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8
    };
    [channel(0), channel(1), channel(2), ((alpha + 2) / 4) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_is_pasted_across_tile_borders() {
        let white = |side| RgbaImage::from_pixel(side, side, [255; 4].into());
        let black = RgbaImage::from_pixel(TILE_PX, TILE_PX, [0, 0, 0, 255].into());
        let mut tiles = Tiles::from([((0, 0), black.clone()), ((1, 0), black.clone())]);
        let mut picture = white(4);
        picture.put_pixel(0, 0, [0; 4].into());
        paste(&mut tiles, &picture, [TILE_PX - 2, 10]);
        let pixel = |tile, x, y| tiles[&(tile, 0)].get_pixel(x, y).0[0];
        assert_eq!(
            pixel(0, TILE_PX - 2, 10),
            0,
            "a transparent corner doesn't cover the map"
        );
        assert_eq!((pixel(0, TILE_PX - 1, 10), pixel(1, 1, 13)), (255, 255));
        assert_eq!((pixel(1, 2, 10), pixel(0, TILE_PX - 2, 14)), (0, 0));
    }

    fn piece(bit: u8, needs: &[&str]) -> Piece {
        Piece {
            layer: Layer::Surface,
            bit,
            needs: needs.iter().map(|s| (*s).into()).collect(),
        }
    }

    #[test]
    fn joint_piece_never_comes_without_its_fragments() {
        let pieces = [piece(0, &["a"]), piece(1, &["b"]), piece(2, &["a", "b"])];
        let sets = |full| incomplete(full, &pieces, Layer::Surface);
        assert_eq!(sets(0b11), [0b10, 0b01, 0]);
        assert_eq!(sets(0b111), [0b011, 0b010, 0b001, 0]);
        // This tile doesn't say whether "b" is found.
        assert_eq!(sets(0b101), [0b001, 0]);
        assert!(sets(0).is_empty());
    }

    fn plain(color: u8) -> RgbaImage {
        RgbaImage::from_pixel(TILE_PX, TILE_PX, [color, color, color, 255].into())
    }

    #[test]
    fn marker_needs_the_smallest_sets_that_show_its_ground() {
        let whole = plain(200);
        // The right half is opened by the first piece, the left one only by both.
        let mut half = plain(20);
        imageops::replace(&mut half, &whole, i64::from(TILE_PX / 2), 0);
        let cell = Cell {
            full: 0b11,
            masks: vec![0b10, 0b01, 0],
        };
        let covers = [plain(20), half, plain(20)];
        let at = |x| uncovered_by(&cell, &covers, &whole, [x, 0]);
        assert_eq!((at(200), at(10)), (vec![0b01], vec![0b11]));
        let sea = [plain(198), plain(198), plain(198)];
        assert_eq!(uncovered_by(&cell, &sea, &whole, [5, 5]), [0; 0]);
    }

    #[test]
    fn hold_appears_with_its_own_bit_and_covers_no_ground() {
        let tiles = Tiles::from([((0, 0), plain(200)), ((9, 9), plain(200))]);
        let mut cells = BTreeMap::from([(
            (0, 0),
            Cell {
                full: 1,
                masks: vec![0],
            },
        )]);
        let mut covers = Covers::from([((0, 0), vec![plain(20)])]);
        hide_hub(&tiles, &mut cells, &mut covers, [100, 100]);
        let hub = 1 << HUB_BIT;
        let cell = &cells[&(0, 0)];
        assert_eq!((cell.full, &cell.masks[..]), (hub | 1, &[hub, 1, 0][..]));
        let shades: Vec<u8> = covers[&(0, 0)]
            .iter()
            .map(|c| c.get_pixel(0, 0)[0])
            .collect();
        assert_eq!(shades, [20, 200, 20]);
        assert!(!cells.contains_key(&(9, 9)));
        let sets = uncovered_by(cell, &covers[&(0, 0)], &tiles[&(0, 0)], [5, 5]);
        assert_eq!(sets, [1]);
    }

    #[test]
    fn cover_file_keeps_only_what_differs() {
        let cell = Cell {
            full: 1,
            masks: vec![0],
        };
        let cells = Cells(BTreeMap::from([("0_0".into(), cell)]));
        let mut cover = plain(200);
        cover.put_pixel(3, 0, [9, 9, 9, 255].into());
        cover.put_pixel(4, 0, [0; 4].into());
        let covers = Covers::from([((0, 0), vec![cover])]);
        let tile = |x| TileId {
            level: MAX_TILE_LEVEL,
            x,
            y: 0,
        };
        let file = cover_file(tile(0), &plain(200), &cells, &covers).unwrap();
        let pixel = |x| file.get_pixel(x, 0).0;
        assert_eq!(
            (pixel(2), pixel(3), pixel(4)),
            (SAME, [9, 9, 9, 255], EMPTY)
        );
        assert!(cover_file(tile(1), &plain(200), &cells, &covers).is_none());
    }

    #[test]
    fn names_and_masks_are_parsed() {
        let name = r"71_MapTile\MENU_MapTile_M00_L0_14_02_0000400a.tpf.dcx";
        assert_eq!(parse_name(name, "M00"), Some((14, 2, 0x400A)));
        assert_eq!(parse_name(name, "M01"), None);
        let xml = br#"<MapTileMaskList id="0"><MapTileMask exists="1" id="1402" mask="16394"/>"#;
        assert_eq!(read_masks(xml).unwrap(), [(1402, 0x400A)].into());
        assert!(read_masks(b"<MapTileMask id=\"1\"/>").is_err());
    }

    #[test]
    fn black_is_empty_only_underground() {
        let source = RgbaImage::from_raw(2, 1, vec![0, 3, 0, 200, 0, 30, 0, 200]).unwrap();
        let clean = |empty| {
            let mut image = source.clone();
            clean_alpha(&mut image, empty);
            image.into_raw()
        };
        assert_eq!(clean(true), [0, 0, 0, 0, 0, 30, 0, 255]);
        assert_eq!(clean(false), [0, 3, 0, 255, 0, 30, 0, 255]);
    }

    #[test]
    fn transparent_pixels_do_not_darken_edges() {
        let (red, none) = ([200, 0, 0, 255], [0, 0, 0, 0]);
        assert_eq!(average([red; 4]), red);
        assert_eq!(average([none; 4]), none);
        assert_eq!(average([red, none, red, none]), [200, 0, 0, 128]);
    }
}
