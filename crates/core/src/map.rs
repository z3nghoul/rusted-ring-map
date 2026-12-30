//! Camera, tile grid and marker grouping.
//!
//! Layer plane: x to the right, y down, from 0 to `MAP_SIZE`.

use std::{collections::HashMap, hash::Hash};

use rstar::{AABB, RTree, primitives::GeomWithData};

use crate::Layer;

/// Map side in layer units, the same for every layer in the game. At zoom 1 a unit is a pixel.
pub const MAP_SIZE: f64 = (TILES * TILE_PX) as f64;
pub const TILE_PX: u32 = 256;
/// Map side in tiles at the most detailed level.
pub const TILES: u32 = 41;
/// At this level a tile pixel equals a layer unit.
pub const MAX_TILE_LEVEL: u8 = 6;

const MIN_ZOOM: f64 = 1.0 / 32.0;
/// Closer than the in-game map at 1920×1080 (2.25): tiles
/// get stretched, but heaps have room to spread out.
pub const MAX_ZOOM: f64 = 4.0;
/// Margin around the map at maximum zoom out, in pixels.
const FIT_MARGIN: f64 = 16.0;
/// Markers aren't grouped from this zoom up.
pub const UNGROUPED_ZOOM: f64 = 0.5;
/// Grouping levels: each is for half the zoom of the one before, the last one for `MIN_ZOOM`.
pub const GROUP_LEVELS: usize = 4;
/// Markers of one category closer than this on screen merge into a group.
const GROUP_RADIUS_PX: f64 = 14.0;

/// Drawn part of the map: top left and bottom right corners. Tiles are blank beyond it.
/// Measured on level 6 tiles, where the art ends sharply.
pub fn drawn_area(layer: Layer) -> [[f64; 2]; 2] {
    match layer {
        // The underground lies on top of the surface.
        Layer::Surface | Layer::Underground => [[3.0, 3.0], [9643.0, 9117.0]],
        Layer::Dlc => [[3036.0, 1866.0], [7913.0, 7803.0]],
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub center: [f64; 2],
    /// Logical screen pixels per layer unit.
    pub zoom: f64,
    /// Size of the map view in logical pixels.
    pub viewport: [f64; 2],
    /// The camera stays inside this part of the map: top left and bottom right corners.
    pub area: [[f64; 2]; 2],
    /// Pixels covered by the panel on the left, so the
    /// map's left edge can be pulled out from under it.
    pub left: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            center: [MAP_SIZE / 2.0; 2],
            zoom: MIN_ZOOM * 2.0,
            viewport: [0.0; 2],
            area: drawn_area(Layer::Surface),
            left: 0.0,
        }
    }
}

impl Camera {
    pub fn to_screen(&self, world: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|i| (world[i] - self.center[i]) * self.zoom + self.viewport[i] / 2.0)
    }

    pub fn to_world(&self, screen: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|i| (screen[i] - self.viewport[i] / 2.0) / self.zoom + self.center[i])
    }

    /// Drags the map along with the cursor by `delta` pixels.
    pub fn pan(&mut self, delta: [f64; 2]) {
        self.center = [0, 1].map(|i| self.center[i] - delta[i] / self.zoom);
        self.settle();
    }

    /// Nearest allowed zoom.
    pub fn clamp_zoom(&self, zoom: f64) -> f64 {
        zoom.clamp(self.min_zoom(), MAX_ZOOM)
    }

    /// Puts the camera back in bounds: the map edge never comes inside the area edge, and a map
    /// smaller than the area is centred.
    pub fn settle(&mut self) {
        self.zoom = self.clamp_zoom(self.zoom);
        self.center = [0, 1].map(|i| {
            let (min, max) = (self.area[0][i], self.area[1][i]);
            let covered = if i == 0 { self.left } else { 0.0 };
            // Half of the window or of its uncovered part; a smaller map is centred there.
            let half = |room: f64| (room / 2.0 / self.zoom).min((max - min) / 2.0);
            let lowest = min + half(self.viewport[i] - covered) - covered / 2.0 / self.zoom;
            let highest = max - half(self.viewport[i]);
            // Not `clamp`: for a centred map the two bounds are equal only up to rounding.
            self.center[i].max(lowest).min(highest)
        });
    }

    /// No smaller than this: the whole map already fits in the area.
    fn min_zoom(&self) -> f64 {
        let [min, max] = self.area;
        let [x, y] = [0, 1].map(|i| (self.viewport[i] - 2.0 * FIT_MARGIN) / (max[i] - min[i]));
        x.min(y).clamp(MIN_ZOOM, MAX_ZOOM)
    }

    /// Sets the view size and puts the camera back in bounds.
    pub fn set_viewport(&mut self, viewport: [f64; 2]) {
        self.viewport = viewport;
        self.settle();
    }

    /// Zooms keeping the point under the cursor in place, as far as the map edges allow.
    pub fn zoom_at(&mut self, screen: [f64; 2], factor: f64) {
        let anchor = self.to_world(screen);
        self.zoom = self.clamp_zoom(self.zoom * factor);
        let moved = self.to_screen(anchor);
        self.pan([screen[0] - moved[0], screen[1] - moved[1]]);
    }

    /// Visible part of the layer, extended by `margin` pixels.
    pub fn visible(&self, margin: f64) -> [[f64; 2]; 2] {
        let [w, h] = self.viewport;
        [
            self.to_world([-margin, -margin]),
            self.to_world([w + margin, h + margin]),
        ]
    }

    /// Tile level whose sharpness is closest to the screen's.
    pub fn tile_level(&self, scale_factor: f64) -> u8 {
        (f64::from(MAX_TILE_LEVEL) + (self.zoom * scale_factor).log2())
            .round()
            .clamp(0.0, f64::from(MAX_TILE_LEVEL)) as u8
    }

    /// Visible tiles of a level, nearest to the screen centre first.
    pub fn visible_tiles(&self, level: u8) -> Vec<TileId> {
        let size = tile_size(level);
        let [min, max] = self.visible(0.0);
        let range = |i: usize| {
            let first = (min[i].max(self.area[0][i]) / size).floor() as u32;
            let end = (max[i].min(self.area[1][i]) / size).ceil() as u32;
            first..end
        };
        let mut tiles: Vec<TileId> = range(1)
            .flat_map(|y| range(0).map(move |x| TileId { level, x, y }))
            .collect();
        let distance = |t: &TileId| {
            let [x, y] = t.origin();
            (x + size / 2.0 - self.center[0]).hypot(y + size / 2.0 - self.center[1])
        };
        tiles.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        tiles
    }
}

/// Each level is twice as coarse as the next. Edge tiles stick out of the map since 41 isn't a
/// power of two.
fn tile_size(level: u8) -> f64 {
    f64::from(TILE_PX << (MAX_TILE_LEVEL - level))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileId {
    pub level: u8,
    pub x: u32,
    pub y: u32,
}

impl TileId {
    /// Tile side in layer units.
    pub fn size(self) -> f64 {
        tile_size(self.level)
    }

    /// Top left corner in layer units.
    pub fn origin(self) -> [f64; 2] {
        [
            f64::from(self.x) * self.size(),
            f64::from(self.y) * self.size(),
        ]
    }

    /// The tile one level coarser that covers this one.
    pub fn parent(self) -> Option<Self> {
        let level = self.level.checked_sub(1)?;
        Some(Self {
            level,
            x: self.x / 2,
            y: self.y / 2,
        })
    }
}

/// A marker or a group of same-category markers on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub pos: [f64; 2],
    /// Marker indices; a single marker has one.
    pub markers: Vec<usize>,
}

/// Marker groups precomputed for each zoom level.
/// Different categories don't group, they just overlap.
pub struct MarkerIndex {
    /// Level zero is ungrouped.
    levels: Vec<RTree<Entry>>,
}

impl MarkerIndex {
    /// Takes the index, kind and position of every marker to show. Only markers of one kind group.
    pub fn new<K: Hash + Eq>(markers: impl IntoIterator<Item = (usize, K, [f64; 2])>) -> Self {
        let mut kinds: HashMap<K, usize> = HashMap::new();
        let single = markers
            .into_iter()
            .map(|(i, kind, pos)| {
                let next = kinds.len();
                let kind = *kinds.entry(kind).or_insert(next);
                GeomWithData::new(
                    pos,
                    Group {
                        kind,
                        markers: vec![i],
                    },
                )
            })
            .collect();
        let mut levels = vec![RTree::bulk_load(single)];
        for level in 1..=GROUP_LEVELS {
            // Radius from the level's smallest zoom, so groups don't touch anywhere in its range.
            let zoom = UNGROUPED_ZOOM / f64::from(1u32 << level);
            let radius = GROUP_RADIUS_PX / zoom;
            levels.push(RTree::bulk_load(group(&levels[level - 1], radius)));
        }
        Self { levels }
    }

    /// Grouping level for a zoom; 0 means ungrouped.
    pub fn level(zoom: f64) -> usize {
        (UNGROUPED_ZOOM / zoom)
            .log2()
            .ceil()
            .clamp(0.0, GROUP_LEVELS as f64) as usize
    }

    pub fn visible(
        &self,
        level: usize,
        [min, max]: [[f64; 2]; 2],
    ) -> impl Iterator<Item = ([f64; 2], &[usize])> {
        self.levels[level]
            .locate_in_envelope(AABB::from_corners(min, max))
            .map(|node| (*node.geom(), node.data.markers.as_slice()))
    }

    /// Everything within `radius` layer units of the point, nearest first.
    pub fn near(&self, level: usize, point: [f64; 2], radius: f64) -> Vec<Node> {
        self.levels[level]
            .nearest_neighbor_iter_with_distance_2(point)
            .take_while(|(_, distance)| *distance <= radius * radius)
            .map(|(node, _)| Node {
                pos: *node.geom(),
                markers: node.data.markers.clone(),
            })
            .collect()
    }
}

struct Group {
    /// Kind index.
    kind: usize,
    markers: Vec<usize>,
}

type Entry = GeomWithData<[f64; 2], Group>;

fn group(finer: &RTree<Entry>, radius: f64) -> Vec<Entry> {
    // A marker belongs to exactly one node, so its first marker identifies the node.
    let count = finer
        .iter()
        .map(|n| n.data.markers[0] + 1)
        .max()
        .unwrap_or(0);
    let mut taken = vec![false; count];
    let mut groups = vec![];
    for node in finer.iter() {
        if taken[node.data.markers[0]] {
            continue;
        }
        let mut sum = [0.0, 0.0];
        let mut markers = vec![];
        for near in finer.locate_within_distance(*node.geom(), radius * radius) {
            let same = near.data.kind == node.data.kind;
            if same && !std::mem::replace(&mut taken[near.data.markers[0]], true) {
                let weight = near.data.markers.len() as f64;
                sum = [0, 1].map(|i| sum[i] + near.geom()[i] * weight);
                markers.extend(&near.data.markers);
            }
        }
        let total = markers.len() as f64;
        groups.push(GeomWithData::new(
            sum.map(|s| s / total),
            Group {
                kind: node.data.kind,
                markers,
            },
        ));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(zoom: f64) -> Camera {
        Camera {
            center: [5000.0, 6000.0],
            zoom,
            viewport: [1280.0, 800.0],
            area: [[0.0; 2], [MAP_SIZE; 2]],
            left: 0.0,
        }
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
    }

    #[test]
    fn screen_and_world_are_inverse() {
        let c = camera(0.7);
        assert!(close(c.to_screen(c.to_world([10.0, 700.0])), [10.0, 700.0]));
        assert!(close(c.to_screen(c.center), [640.0, 400.0]));
    }

    #[test]
    fn zoom_keeps_point_under_cursor() {
        let mut c = camera(0.7);
        let cursor = [900.0, 100.0];
        let before = c.to_world(cursor);
        c.zoom_at(cursor, 1.5);
        assert!(close(c.to_world(cursor), before));
        c.zoom_at(cursor, 1e9);
        assert_eq!(c.zoom, MAX_ZOOM);
        assert!(close(c.to_world(cursor), before));
    }

    #[test]
    fn zoom_out_stops_when_whole_map_fits_and_is_centered() {
        let mut c = camera(0.7);
        let cursor = [700.0, 300.0];
        c.zoom_at(cursor, 0.0);
        assert!((c.zoom * MAP_SIZE - (800.0 - 2.0 * FIT_MARGIN)).abs() < 1e-6);
        assert_eq!(c.center, [MAP_SIZE / 2.0; 2]);
        let limit = c.zoom;
        c.zoom_at(cursor, 0.5);
        assert_eq!(c.zoom, limit);
    }

    #[test]
    fn map_edge_never_leaves_viewport_edge() {
        let mut c = camera(0.7);
        // Zoomed at the screen corner: the map edge sticks to the area edge.
        c.pan([1e9, 1e9]);
        assert!(close(c.to_screen([0.0; 2]), [0.0; 2]));
        c.zoom_at([1280.0, 800.0], 0.5);
        assert!(close(c.to_screen([0.0; 2]), [0.0; 2]));
        // The map is wider than the area only vertically.
        c.zoom_at([0.0; 2], 0.1 / c.zoom);
        c.pan([500.0, -1e9]);
        assert_eq!(c.center[0], MAP_SIZE / 2.0);
        assert!(close([0.0, c.to_screen([MAP_SIZE; 2])[1]], [0.0, 800.0]));
        // The window grew while the camera was at the edge.
        c.zoom = 1.0;
        c.center = [MAP_SIZE - 640.0, MAP_SIZE - 400.0];
        c.set_viewport([2000.0, 1000.0]);
        assert!(close(c.to_screen([MAP_SIZE; 2]), [2000.0, 1000.0]));
    }

    #[test]
    fn empty_field_around_the_drawing_is_out_of_reach() {
        for layer in [Layer::Surface, Layer::Underground, Layer::Dlc] {
            let area = drawn_area(layer);
            let [min, max] = area;
            let mut c = Camera {
                area,
                ..camera(0.7)
            };
            for (far, corner, edge) in [(1e9, min, [0.0, 0.0]), (-1e9, max, [1280.0, 800.0])] {
                c.pan([far, far]);
                assert!(close(c.to_screen(corner), edge), "{layer:?}");
                let tiles = c.visible_tiles(MAX_TILE_LEVEL);
                assert!(tiles.iter().all(|t| {
                    let (o, size) = (t.origin(), t.size());
                    (0..2).all(|i| o[i] < max[i] && o[i] + size > min[i])
                }));
            }
            // The whole map: centred, with a margin on the tighter side.
            c.zoom_at([10.0, 10.0], 0.0);
            let (a, b) = (c.to_screen(min), c.to_screen(max));
            assert!((a[1] - FIT_MARGIN).abs() < 1e-6 && (b[1] - 800.0 + FIT_MARGIN).abs() < 1e-6);
            assert!((a[0] + b[0] - 1280.0).abs() < 1e-6 && a[0] > FIT_MARGIN);
        }
    }

    /// The panel covers the left edge: the map can be moved far enough to pull it out.
    #[test]
    fn covered_left_edge_can_be_pulled_out() {
        for (zoom, edge) in [
            (1.0, 300.0),
            (0.08, 300.0 + (980.0 - 0.08 * MAP_SIZE) / 2.0),
        ] {
            let mut c = camera(zoom);
            c.pan([1e9, 0.0]);
            let was = c.to_screen([0.0; 2])[0];
            c.left = 300.0;
            c.settle();
            assert!(
                (c.to_screen([0.0; 2])[0] - was).abs() < 1e-6,
                "doesn't move on its own"
            );
            c.pan([1e9, 0.0]);
            assert!(
                (c.to_screen([0.0; 2])[0] - edge).abs() < 1e-6,
                "zoom {zoom}"
            );
            // The right bound is unchanged, and without the panel the map moves back.
            c.left = 0.0;
            c.settle();
            assert!((c.to_screen([0.0; 2])[0] - was).abs() < 1e-6);
        }
    }

    #[test]
    fn resizing_raises_zoom_only_to_the_limit() {
        // A saved position with a zoom below the limit.
        let mut c = camera(MIN_ZOOM);
        c.set_viewport([900.0, 1000.0]);
        assert!((c.zoom * MAP_SIZE - (900.0 - 2.0 * FIT_MARGIN)).abs() < 1e-6);
        let small = c.zoom;
        c.set_viewport([400.0, 1000.0]);
        assert_eq!(c.zoom, small, "shrunk window: zoom unchanged");
        c.set_viewport([1500.0, 1200.0]);
        assert!(c.zoom > small);
        c.zoom = 2.0;
        c.set_viewport([1600.0, 1300.0]);
        assert_eq!(c.zoom, 2.0);
        c.zoom = 8.0;
        c.set_viewport([1600.0, 1300.0]);
        assert_eq!(c.zoom, MAX_ZOOM, "old position above the limit");
        // No view yet, or a tiny one.
        c.set_viewport([0.0, 0.0]);
        c.zoom_at([0.0, 0.0], 0.0);
        assert_eq!(c.zoom, MIN_ZOOM);
    }

    #[test]
    fn pan_follows_cursor_and_stops_at_edge() {
        let mut c = camera(2.0);
        c.pan([100.0, -50.0]);
        assert!(close(c.center, [4950.0, 6025.0]));
        c.pan([1e9, -1e9]);
        assert_eq!(c.center, [320.0, MAP_SIZE - 200.0]);
    }

    #[test]
    fn tiles_cover_screen_and_stay_on_map() {
        for (center, zoom) in [
            ([5000.0, 6000.0], 1.0),
            ([0.0, MAP_SIZE], 0.3),
            ([8000.0; 2], 0.04),
        ] {
            let c = Camera {
                center,
                zoom,
                ..camera(zoom)
            };
            let level = c.tile_level(1.0);
            let tiles = c.visible_tiles(level);
            for screen in [
                [0.0, 0.0],
                [1279.0, 0.0],
                [0.0, 799.0],
                [1279.0, 799.0],
                [640.0, 400.0],
            ] {
                let p = c.to_world(screen);
                let on_map = p.iter().all(|v| (0.0..MAP_SIZE).contains(v));
                let covered = tiles.iter().any(|t| {
                    let o = t.origin();
                    (0..2).all(|i| (o[i]..o[i] + t.size()).contains(&p[i]))
                });
                assert!(covered || !on_map, "{center:?} {zoom} {screen:?}");
            }
            assert!(
                tiles
                    .iter()
                    .all(|t| t.origin().iter().all(|v| *v < MAP_SIZE))
            );
        }
    }

    #[test]
    fn tile_level_matches_sharpness() {
        assert_eq!(camera(1.0).tile_level(1.0), MAX_TILE_LEVEL);
        assert_eq!(camera(0.5).tile_level(1.0), MAX_TILE_LEVEL - 1);
        assert_eq!(camera(0.5).tile_level(2.0), MAX_TILE_LEVEL);
        assert_eq!(camera(8.0).tile_level(2.0), MAX_TILE_LEVEL);
        assert_eq!(camera(1e-6).tile_level(1.0), 0);
    }

    #[test]
    fn parents_lead_to_the_root() {
        let t = TileId {
            level: 2,
            x: 3,
            y: 1,
        };
        assert_eq!(
            t.parent(),
            Some(TileId {
                level: 1,
                x: 1,
                y: 0
            })
        );
        assert_eq!(t.parent().unwrap().parent().unwrap().parent(), None);
    }

    /// A 50x50 grid with step 300 and one more marker on top of the first.
    fn index() -> MarkerIndex {
        let grid = (0..2500).map(|i| (i, "a", [(i % 50) as f64 * 300.0, (i / 50) as f64 * 300.0]));
        MarkerIndex::new(grid.chain([(2500, "a", [0.0, 0.0])]))
    }

    #[test]
    fn every_level_keeps_each_marker_once() {
        let index = index();
        let mut sizes = vec![];
        for level in 0..=GROUP_LEVELS {
            let nodes: Vec<_> = index.visible(level, [[-1.0; 2], [15000.0; 2]]).collect();
            let mut markers: Vec<usize> =
                nodes.iter().flat_map(|(_, m)| m.iter().copied()).collect();
            markers.sort();
            assert_eq!(markers, (0..=2500).collect::<Vec<_>>(), "level {level}");
            sizes.push(nodes.len());
        }
        assert_eq!(sizes[0], 2501);
        assert!(sizes[GROUP_LEVELS] < 600, "{sizes:?}");
        assert_eq!(
            MarkerIndex::new([(0, (), [0.0; 2])][..0].iter().copied()).near(1, [0.0; 2], 1e9),
            []
        );
    }

    #[test]
    fn different_categories_never_merge() {
        // All on one point: three markers of each of two categories.
        let index =
            MarkerIndex::new((0..6).map(|i| (i, if i % 2 == 0 { "a" } else { "b" }, [500.0; 2])));
        for level in 1..=GROUP_LEVELS {
            let mut groups: Vec<Vec<usize>> = index
                .near(level, [500.0; 2], 1.0)
                .into_iter()
                .map(|n| n.markers)
                .collect();
            groups.iter_mut().for_each(|g| g.sort());
            groups.sort();
            assert_eq!(groups, [[0, 2, 4], [1, 3, 5]], "level {level}");
        }
    }

    #[test]
    fn level_follows_zoom() {
        let levels = [8.0, 0.5, 0.49, 0.25, 0.2, MIN_ZOOM].map(MarkerIndex::level);
        assert_eq!(levels, [0, 0, 1, 1, 2, GROUP_LEVELS]);
    }

    #[test]
    fn near_returns_stacked_markers_nearest_first() {
        let index = index();
        let mut stacked: Vec<usize> = index
            .near(0, [3.0, 0.0], 10.0)
            .into_iter()
            .flat_map(|n| n.markers)
            .collect();
        stacked.sort();
        assert_eq!(stacked, [0, 2500]);
        assert_eq!(index.near(0, [290.0, 0.0], 295.0)[0].markers, [1]);
        assert_eq!(index.near(0, [150.0, 150.0], 10.0), []);
    }
}
