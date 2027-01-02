//! Cache of map pictures: tiles from `data/tiles`, and test ones.

use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    path::PathBuf,
    sync::Arc,
};

use gpui_kit::RenderImage;
use image::{Frame, ImageFormat, Rgba, RgbaImage};
use tracker_core::{
    Layer, PICTURE_FILES,
    fog::{Cells, EMPTY, SAME},
    map::{TILE_PX, TileId},
};

/// Layer, its found pieces and the tile.
pub type TileKey = (Layer, u32, TileId);

/// Border around a tile image, in its pixels.
pub const TILE_BORDER: u32 = 1;
const TILE_BYTES: usize = (TILE_PX * TILE_PX * 4) as usize;
/// The textures of these tiles take as much on the GPU.
const CACHE_BYTES: usize = 128 * 1024 * 1024;
const MAX_LOADING: usize = 16;

struct Tile {
    image: Arc<RenderImage>,
    used: u64,
}

pub struct TileCache {
    ready: HashMap<TileKey, Tile>,
    loading: HashSet<TileKey>,
    frame: u64,
    capacity: usize,
}

impl TileCache {
    pub fn new() -> Self {
        Self {
            ready: HashMap::new(),
            loading: HashSet::new(),
            frame: 0,
            capacity: CACHE_BYTES / TILE_BYTES,
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// The ready tile or, while it loads, the nearest coarser one.
    pub fn best(&mut self, (layer, found, id): TileKey) -> Option<(TileId, Arc<RenderImage>)> {
        let mut next = Some(id);
        while let Some(id) = next {
            if let Some(tile) = self.ready.get_mut(&(layer, found, id)) {
                tile.used = self.frame;
                return Some((id, tile.image.clone()));
            }
            next = id.parent();
        }
        None
    }

    /// Which of the wanted tiles to start loading now. The order of `wanted` sets priority.
    pub fn start_loading(&mut self, wanted: impl IntoIterator<Item = TileKey>) -> Vec<TileKey> {
        let mut started = vec![];
        for id in wanted {
            if self.loading.len() >= MAX_LOADING {
                break;
            }
            if !self.ready.contains_key(&id) && self.loading.insert(id) {
                started.push(id);
            }
        }
        started
    }

    pub fn finish_loading(&mut self, id: TileKey, image: Arc<RenderImage>) {
        self.loading.remove(&id);
        self.ready.insert(
            id,
            Tile {
                image,
                used: self.frame,
            },
        );
    }

    /// Removes long unshown tiles over the limit; the caller must free their textures.
    /// Tiles of the current frame stay even over the limit.
    pub fn evict(&mut self) -> Vec<Arc<RenderImage>> {
        let excess = self.ready.len().saturating_sub(self.capacity);
        if excess == 0 {
            return vec![];
        }
        let mut old: Vec<(u64, TileKey)> = self
            .ready
            .iter()
            .filter(|(_, tile)| tile.used < self.frame)
            .map(|(id, tile)| (tile.used, *id))
            .collect();
        old.sort_by_key(|(used, _)| *used);
        old.iter()
            .take(excess)
            .filter_map(|(_, id)| self.ready.remove(id))
            .map(|t| t.image)
            .collect()
    }
}

/// The prepared tiles and how each layer's picture is covered.
pub struct TileFolder {
    path: PathBuf,
    cells: HashMap<Layer, Cells>,
}

impl TileFolder {
    pub fn open(path: PathBuf) -> Self {
        let cells = [Layer::Surface, Layer::Underground, Layer::Dlc].map(|layer| {
            // Without the DLC its folder doesn't exist.
            let cells = Cells::read(&path.join(layer.folder())).unwrap_or_default();
            (layer, cells)
        });
        Self {
            cells: cells.into(),
            path,
        }
    }

    fn picture(&self, layer: Layer, name: String) -> Option<RgbaImage> {
        let path = self.path.join(layer.folder()).join(name);
        match std::fs::read(&path) {
            Ok(data) => image::load_from_memory_with_format(&data, ImageFormat::WebP)
                .inspect_err(|e| eprintln!("{}: {e}", path.display()))
                .ok()
                .map(|image| image.into_rgba8()),
            // Fully transparent underground tiles aren't written.
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                None
            }
        }
    }

    /// The tile as the game shows it with only these pieces found.
    fn tile(&self, (layer, found, id): TileKey) -> RgbaImage {
        let TileId { level, x, y } = id;
        let whole = self.picture(layer, format!("{level}/{x}_{y}.{PICTURE_FILES}"));
        let patches = self.cells[&layer].patches(id, found);
        if patches.is_empty() {
            return whole.unwrap_or_else(|| RgbaImage::new(1, 1));
        }
        let mut tile = whole.unwrap_or_else(|| RgbaImage::new(TILE_PX, TILE_PX));
        let Some(cover) = self.picture(layer, format!("{level}/{x}_{y}.fog.{PICTURE_FILES}"))
        else {
            return tile;
        };
        for patch in patches {
            let [left, top] = patch.from;
            if left + patch.side > cover.width() || top + patch.side > cover.height() {
                continue;
            }
            for y in 0..patch.side {
                for x in 0..patch.side {
                    let pixel = match cover.get_pixel(left + x, top + y).0 {
                        SAME => continue,
                        EMPTY => [0; 4],
                        pixel => pixel,
                    };
                    tile.put_pixel(patch.to[0] + x, patch.to[1] + y, pixel.into());
                }
            }
        }
        tile
    }
}

/// A tile from the `tiles` folder, or a test one without it.
pub fn load_tile(folder: Option<&TileFolder>, key: TileKey) -> Arc<RenderImage> {
    let Some(folder) = folder else {
        return render_test_tile(key);
    };
    let mut image = folder.tile(key);
    // gpui expects BGRA order.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    with_border(&image)
}

/// Edge pixels are repeated outwards by `TILE_BORDER`. Without it, stretching blends emptiness into
/// the edge and seams show between tiles.
fn with_border(image: &RgbaImage) -> Arc<RenderImage> {
    let (width, height) = image.dimensions();
    let inside = |v: u32, size: u32| v.saturating_sub(TILE_BORDER).min(size - 1);
    let image = RgbaImage::from_fn(width + 2 * TILE_BORDER, height + 2 * TILE_BORDER, |x, y| {
        *image.get_pixel(inside(x, width), inside(y, height))
    });
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

/// A neutral grid instead of the map: 1024-unit cells are the same at all levels, and a frame shows
/// the tile edges. The underground is transparent except for the caves.
fn render_test_tile((layer, _, id): TileKey) -> Arc<RenderImage> {
    let units_per_px = id.size() / f64::from(TILE_PX);
    let [left, top] = id.origin();
    let tint = match layer {
        Layer::Surface => [6, 2, 0],
        Layer::Underground => [44, 18, 10],
        Layer::Dlc => [0, 12, 26],
    };
    let image = RgbaImage::from_fn(TILE_PX, TILE_PX, |px, py| {
        let [x, y] = [
            left + f64::from(px) * units_per_px,
            top + f64::from(py) * units_per_px,
        ];
        let cave = (x / 1500.0).sin() + (y / 1100.0).cos() + (x / 3100.0 + y / 2300.0).sin();
        if layer == Layer::Underground && cave < 0.3 {
            return Rgba([0; 4]);
        }
        let shade = if px == 0 || py == 0 {
            74
        } else if ((x / 1024.0) as u32 + (y / 1024.0) as u32).is_multiple_of(2) {
            38
        } else {
            46
        };
        // gpui expects BGRA order.
        let [b, g, r] = tint.map(|t| shade + t);
        Rgba([b, g, r, 255])
    });
    with_border(&image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracker_core::fog::ALL;

    fn id(level: u8, x: u32) -> TileKey {
        (Layer::Surface, ALL, TileId { level, x, y: 0 })
    }

    fn cache(capacity: usize, ids: &[TileKey]) -> TileCache {
        let mut cache = TileCache {
            capacity,
            ..TileCache::new()
        };
        for &id in ids {
            cache.finish_loading(id, render_test_tile(id));
        }
        cache
    }

    #[test]
    fn coarser_tile_replaces_missing_one() {
        let mut cache = cache(9, &[id(0, 0), id(2, 1)]);
        assert_eq!(cache.best(id(2, 1)).unwrap().0, id(2, 1).2);
        assert_eq!(cache.best(id(3, 3)).unwrap().0, id(2, 1).2);
        assert_eq!(cache.best(id(3, 7)).unwrap().0, id(0, 0).2);
        assert!(
            cache.best((Layer::Dlc, ALL, id(2, 1).2)).is_none(),
            "layers do not mix"
        );
        assert!(TileCache::new().best(id(3, 7)).is_none());
    }

    #[test]
    fn tiles_come_from_folder_and_missing_ones_are_empty() {
        let dir = std::env::temp_dir().join(format!("rrm-tiles-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("dlc/2")).unwrap();
        let red = RgbaImage::from_pixel(2, 2, Rgba([200, 10, 0, 255]));
        red.save(dir.join("dlc/2/1_0.webp")).unwrap();
        std::fs::write(dir.join("dlc/2/2_0.webp"), "не картинка").unwrap();
        let load = |x| {
            let key = (Layer::Dlc, ALL, id(2, x).2);
            load_tile(Some(&TileFolder::open(dir.clone())), key)
                .as_bytes(0)
                .unwrap()[..4]
                .to_vec()
        };
        let pixels = [load(1), load(2), load(3)];
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(pixels, [vec![0, 10, 200, 255], vec![0; 4], vec![0; 4]]);
    }

    #[test]
    fn covered_cells_are_drawn_over_the_whole_tile() {
        let dir = std::env::temp_dir().join(format!("rrm-fog-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("surface/5")).unwrap();
        let plain = |w, h, v| RgbaImage::from_pixel(w, h, Rgba([v, v, v, 255]));
        plain(256, 256, 200)
            .save(dir.join("surface/5/0_0.webp"))
            .unwrap();
        let mut cover = plain(256, 128, 20);
        cover.put_pixel(1, 0, Rgba(SAME));
        cover.put_pixel(2, 0, Rgba(EMPTY));
        cover.save(dir.join("surface/5/0_0.fog.webp")).unwrap();
        // The top right cell of four.
        std::fs::write(
            dir.join("surface/fog.json"),
            r#"{"1_0": {"full": 1, "masks": [0]}}"#,
        )
        .unwrap();
        let folder = TileFolder::open(dir.clone());
        let tile = |found| folder.tile((Layer::Surface, found, id(5, 0).2));
        let (covered, open) = (tile(2), tile(1));
        std::fs::remove_dir_all(&dir).unwrap();
        let shades = |tile: &RgbaImage| {
            [(127, 0), (128, 0), (129, 0), (130, 0), (128, 128)].map(|(x, y)| tile[(x, y)][0])
        };
        assert_eq!(shades(&covered), [200, 20, 200, 0, 200]);
        assert_eq!(covered[(130, 0)][3], 0, "a hole stays a hole");
        assert_eq!(shades(&open), [200; 5]);
    }

    #[test]
    fn evicts_oldest_but_never_the_current_frame() {
        let mut cache = cache(1, &[id(2, 0), id(2, 1), id(2, 2)]);
        cache.begin_frame();
        cache.best(id(2, 0));
        cache.begin_frame();
        cache.best(id(2, 1));
        cache.best(id(2, 2));
        assert_eq!(cache.evict().len(), 1);
        assert!(!cache.ready.contains_key(&id(2, 0)));
        assert_eq!(cache.ready.len(), 2);
    }

    #[test]
    fn loads_each_tile_once_and_limits_parallel_work() {
        let mut cache = cache(9, &[id(6, 0)]);
        let wanted = || (0..40).map(|x| id(6, x));
        let first = cache.start_loading(wanted());
        assert_eq!(
            first,
            (1..=MAX_LOADING as u32)
                .map(|x| id(6, x))
                .collect::<Vec<_>>()
        );
        assert!(cache.start_loading(wanted()).is_empty());
        cache.finish_loading(first[0], render_test_tile(first[0]));
        assert_eq!(
            cache.start_loading(wanted()),
            [id(6, MAX_LOADING as u32 + 1)]
        );
    }
}
