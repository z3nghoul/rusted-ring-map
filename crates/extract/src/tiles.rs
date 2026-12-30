//! Map pictures: `71_maptile` -> `tiles/<layer>/<level>/<x>_<y>.webp`.
//!
//! The game has several variants of each tile, one bit per map fragment
//! found. The "everything found" variant is listed in `71_maptile.mtmskbnd`.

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
    Layer, PICTURE_FILES,
    map::{MAX_TILE_LEVEL, TILE_PX, TILES},
};

use crate::{Result, Step, archive::Game, bail, bytes::Bytes, files, formats, icons, pictures};

/// Map id in the game files and the app's layer.
const MAPS: [(&str, Layer, Step); 3] = [
    ("M00", Layer::Surface, Step::Surface),
    ("M01", Layer::Underground, Step::Underground),
    ("M10", Layer::Dlc, Step::Dlc),
];

type Tiles = HashMap<(u32, u32), RgbaImage>;

/// Roundtable Hold: the game tiles show sea in its place. The picture comes from the interface
/// (`MENU_FL_Hub`); position and size are fitted by eye: the game data has none, and the `m11_10`
/// markers lie within a radius of 57 around this point.
const HUB: &str = "menu/FL_Hub";
const HUB_CENTER: [u32; 2] = [2860, 7595];
/// Side of the picture in layer units; the Hold itself takes about 85% of it.
const HUB_SIDE: u32 = 170;

pub fn extract(game: &Game, out: &Path, step: &(dyn Fn(Step) + Sync)) -> Result<()> {
    let header = game.file("/menu/71_maptile.tpfbhd")?;
    let files = formats::container(&header)?;
    let masks = game.file("/menu/71_maptile.mtmskbnd.dcx")?;
    for (map, layer, now) in MAPS {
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
        let mut tiles = variants
            .into_par_iter()
            .map(|((x, y), variants)| {
                let mask = masks.get(&(x * 100 + y)).copied().unwrap_or(0);
                let Some(file) = variants.get(&mask) else {
                    bail!("{map} {x} {y}: no variant {mask:08x}");
                };
                let data = game.part("/menu/71_maptile.tpfbdt", file.offset, file.size)?;
                // The game numbers rows from bottom to top.
                let mut image = decode(&game.unpack(data)?)?;
                clean_alpha(&mut image, layer == Layer::Underground);
                Ok(((x, TILES - 1 - y), image))
            })
            .collect::<Result<Tiles>>()?;
        // Pasted into the most detailed level; the others get it through downscaling.
        if layer == Layer::Surface {
            let hub = icons::sprite(game, HUB)?;
            let hub = imageops::resize(&hub, HUB_SIDE, HUB_SIDE, Lanczos3);
            paste(&mut tiles, &hub, HUB_CENTER.map(|c| c - HUB_SIDE / 2));
        }

        let folder = out.join("tiles").join(layer.folder());
        for level in (0..=MAX_TILE_LEVEL).rev() {
            if level < MAX_TILE_LEVEL {
                tiles = halve(&tiles);
            }
            tiles.retain(|_, image| image.pixels().any(|p| p[3] != 0));
            let folder = folder.join(level.to_string());
            files::create_folder(&folder)?;
            tiles.par_iter().try_for_each(|((x, y), image)| {
                pictures::save(&folder.join(format!("{x}_{y}.{PICTURE_FILES}")), image)
            })?;
        }
    }
    Ok(())
}

/// Draws a picture over the most detailed tiles; `at` is its top left corner.
fn paste(tiles: &mut Tiles, picture: &RgbaImage, at: [u32; 2]) {
    for (&(x, y), tile) in tiles.iter_mut() {
        let [left, top] =
            [(x, at[0]), (y, at[1])].map(|(tile, at)| i64::from(at) - i64::from(tile * TILE_PX));
        imageops::overlay(tile, picture, left, top);
    }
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
