//! Item pictures, map and menu icons from atlases: `icons/item/<iconId>.webp`,
//! `icons/map/<name>.webp`, `icons/menu/<name>.webp`.
//!
//! An atlas is a `DDS` inside `01_common.tpf`; sprite positions are in `01_common.sblytbnd`.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use image::{RgbaImage, imageops};
use rayon::prelude::*;
use serde_json::Value;
use tracker_core::{Categories, MarkerData, PICTURE_FILES, PLAYER, STAMPS};

use crate::{Result, archive::Game, bail, bytes::Bytes, files, formats, pictures};

/// Side of the output image: enough for both the marker up close and the card.
const SIDE: u32 = 128;

#[derive(Debug, PartialEq)]
struct Sprite {
    atlas: String,
    place: [u32; 4],
}

/// Extracts marker pictures and category icons; returns the ones missing from the atlases.
pub fn extract(game: &Game, out: &Path, data: &MarkerData) -> Result<Vec<String>> {
    let mut wanted = BTreeSet::new();
    wanted.extend(
        Categories::builtin()
            .all
            .into_iter()
            .filter_map(|c| c.art.icon),
    );
    wanted.extend(STAMPS.map(|n| format!("map/memo_{n}")));
    wanted.insert(PLAYER.into());
    named(&serde_json::to_value(data)?, &mut wanted);

    let sprites = layout(game)?;
    // Atlas -> what to cut from it.
    let mut atlases: BTreeMap<&str, Vec<(&str, [u32; 4])>> = BTreeMap::new();
    for name in &wanted {
        if let Some(sprite) = sprites.get(name) {
            atlases
                .entry(&sprite.atlas)
                .or_default()
                .push((name, sprite.place));
        }
    }

    for folder in ["item", "map", "menu"] {
        files::create_folder(&out.join("icons").join(folder))?;
    }
    let textures = game.file("/menu/hi/01_common.tpf.dcx")?;
    for (atlas, list) in atlases {
        let image = pictures::decode(texture(&textures, atlas)?)?;
        list.par_iter()
            .try_for_each(|&(name, [x, y, width, height])| -> Result<()> {
                if x + width > image.width() || y + height > image.height() {
                    bail!("{name}: outside the atlas {atlas}");
                }
                let sprite = imageops::crop_imm(&image, x, y, width, height).to_image();
                let file = format!("{name}.{PICTURE_FILES}");
                pictures::save(&out.join("icons").join(file), &square(sprite))
            })?;
    }
    wanted.retain(|name| !sprites.contains_key(name));
    Ok(wanted.into_iter().collect())
}

/// All pictures named in the data, wherever they are: the key is always `picture`.
fn named(value: &Value, wanted: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                match value.as_str() {
                    Some(name) if key == "picture" => _ = wanted.insert(name.into()),
                    _ => named(value, wanted),
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|value| named(value, wanted)),
        _ => {}
    }
}

/// Where each picture sits in the atlases.
fn layout(game: &Game) -> Result<BTreeMap<String, Sprite>> {
    let layouts = game.file("/menu/hi/01_common.sblytbnd.dcx")?;
    let mut sprites = BTreeMap::new();
    for file in formats::container(&layouts)? {
        read_layout(std::str::from_utf8(file.data(&layouts)?)?, &mut sprites)?;
    }
    Ok(sprites)
}

/// One picture from an atlas at its own size.
pub fn sprite(game: &Game, name: &str) -> Result<RgbaImage> {
    let sprites = layout(game)?;
    let Some(sprite) = sprites.get(name) else {
        bail!("no {name} in the atlases");
    };
    let [x, y, width, height] = sprite.place;
    let textures = game.file("/menu/hi/01_common.tpf.dcx")?;
    let atlas = pictures::decode(texture(&textures, &sprite.atlas)?)?;
    Ok(imageops::crop_imm(&atlas, x, y, width, height).to_image())
}

/// The whole picture in a `SIDE` square: a large one is shrunk, a small one centred.
fn square(sprite: RgbaImage) -> RgbaImage {
    let (width, height) = sprite.dimensions();
    let longest = width.max(height);
    let sprite = if longest > SIDE {
        let [w, h] = [width, height].map(|v| (v * SIDE / longest).max(1));
        imageops::resize(&sprite, w, h, imageops::FilterType::Triangle)
    } else {
        sprite
    };
    let mut canvas = RgbaImage::new(SIDE, SIDE);
    let x = (SIDE - sprite.width()) / 2;
    let y = (SIDE - sprite.height()) / 2;
    imageops::replace(&mut canvas, &sprite, x.into(), y.into());
    canvas
}

/// `MENU_ItemIcon_00001.png` -> `item/1`, `MENU_MAP_04.png` -> `map/04`,
/// `MENU_FL_Arts.png` -> `menu/FL_Arts`.
fn sprite_name(file: &str) -> Option<String> {
    let file = file.strip_suffix(".png")?;
    if let Some(number) = file.strip_prefix("MENU_ItemIcon_") {
        return Some(format!("item/{}", number.parse::<u32>().ok()?));
    }
    if let Some(name) = file.strip_prefix("MENU_MAP_") {
        return Some(format!("map/{name}"));
    }
    Some(format!("menu/{}", file.strip_prefix("MENU_")?))
}

fn read_layout(text: &str, sprites: &mut BTreeMap<String, Sprite>) -> Result<()> {
    let attribute = |tag: &str, name: &str| -> Option<String> {
        let (_, value) = tag.split_once(&format!(" {name}=\""))?;
        Some(value.split('"').next()?.into())
    };
    let Some(atlas) = attribute(text, "imagePath") else {
        bail!("no imagePath in the atlas layout");
    };
    let atlas = atlas.trim_end_matches(".png");
    for tag in text.split("<SubTexture").skip(1) {
        let number = |name| attribute(tag, name).and_then(|v| v.parse().ok());
        let place = ["x", "y", "width", "height"].map(number);
        let (Some(file), [Some(x), Some(y), Some(width), Some(height)]) =
            (attribute(tag, "name"), place)
        else {
            bail!("unknown icon in the atlas {atlas}");
        };
        if let Some(name) = sprite_name(&file) {
            let sprite = Sprite {
                atlas: atlas.into(),
                place: [x, y, width, height],
            };
            sprites.insert(name, sprite);
        }
    }
    Ok(())
}

/// `DDS` from a `TPF` by texture name.
fn texture<'a>(tpf: &'a [u8], name: &str) -> Result<&'a [u8]> {
    let bytes = Bytes(tpf);
    for i in 0..bytes.u32(8)? as usize {
        let at = 0x10 + i * 0x14;
        let mut place = bytes.u32(at + 12)? as usize;
        let mut own = String::new();
        while let Ok(c @ 1..) = bytes.u16(place) {
            own.extend(char::from_u32(c.into()));
            place += 2;
        }
        if own == name {
            return bytes.slice(bytes.u32(at)? as usize, bytes.u32(at + 4)? as usize);
        }
    }
    bail!("no texture {name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_picture_is_collected() {
        let data = serde_json::json!({
            "markers": [{"picture": "map/1", "items": [{"picture": "item/2"}]}],
            "characters": [{"shop": [{"item": {"picture": "item/3"}}]}],
        });
        let mut wanted = BTreeSet::new();
        named(&data, &mut wanted);
        assert_eq!(Vec::from_iter(wanted), ["item/2", "item/3", "map/1"]);
    }

    #[test]
    fn layout_gives_item_and_map_sprites() {
        let xml = r#"<TextureAtlas imagePath="SB_Icon_00.png">
            <SubTexture name="MENU_ItemIcon_00007.png" x="1" y="2" width="3" height="4" half="0"/>
            <SubTexture name="MENU_MAP_Church.png" x="5" y="6" width="7" height="8"/>
            <SubTexture name="MENU_FL_Arts.png" x="7" y="7" width="7" height="7"/>
            <SubTexture name="other.png" x="0" y="0" width="1" height="1"/>"#;
        let mut sprites = BTreeMap::new();
        read_layout(xml, &mut sprites).unwrap();
        let names: Vec<_> = sprites.keys().map(String::as_str).collect();
        assert_eq!(names, ["item/7", "map/Church", "menu/FL_Arts"]);
        assert_eq!(sprites["item/7"].atlas, "SB_Icon_00");
        assert_eq!(sprites["item/7"].place, [1, 2, 3, 4]);
        assert!(read_layout("<SubTexture/>", &mut sprites).is_err());
    }

    #[test]
    fn pictures_fit_the_square() {
        let big = square(RgbaImage::from_pixel(256, 64, [9, 9, 9, 255].into()));
        assert_eq!(big.dimensions(), (SIDE, SIDE));
        assert_eq!((big.get_pixel(0, 64)[3], big.get_pixel(64, 0)[3]), (255, 0));
        let small = square(RgbaImage::from_pixel(2, 2, [9, 9, 9, 255].into()));
        assert_eq!(
            (small.get_pixel(64, 64)[3], small.get_pixel(0, 0)[3]),
            (255, 0)
        );
    }
}
