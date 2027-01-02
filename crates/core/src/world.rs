//! Coordinates: game map -> common world -> layer picture.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::Layer;

/// An open world tile in game units.
const CELL: f64 = 256.0;
const BASE_WORLD: u8 = 60;
const DLC_WORLD: u8 = 61;
const UNDERGROUND_AREA: u8 = 12;
/// Top left corner of the picture in world space. Scale is one to one,
/// the Z axis is flipped in the picture. Surface, underground and DLC
/// use the same numbers: checked against graces on the map art.
const MAP_LEFT: f64 = 7042.0;
const MAP_TOP: f64 = 16511.0;

/// Roundtable Hold lies in no part of the world: the game draws it over the clouds.
pub const HUB: MapId = MapId([11, 10, 0]);
/// It's a few rooms, so at true scale its people and goods would lie in one heap.
pub const HUB_SCALE: f64 = 6.0;

/// Game map `mAA_BB_CC`: area and two parts of the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MapId(pub [u8; 3]);

impl std::fmt::Display for MapId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [area, x, z] = self.0;
        write!(f, "m{area:02}_{x:02}_{z:02}_00")
    }
}

/// A spot on the picture: x to the right, height, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPlace {
    pub dlc: bool,
    pub pos: [f64; 3],
}

/// Origins of dungeon maps on the picture, used to put a position from a save on the map.
/// The open world needs no table.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Origins(BTreeMap<String, (Layer, [f64; 3])>);

impl Origins {
    /// Layer and spot on the picture; `None` if the map isn't on it.
    pub fn place(&self, map: MapId, pos: [f64; 3]) -> Option<(Layer, [f64; 3])> {
        let (layer, start) = match map.0[0] {
            BASE_WORLD | DLC_WORLD => {
                let start = Conversions::default().place(map, [0.0; 3])?;
                (layer(map, start.dlc), start.pos)
            }
            _ => *self.0.get(&map.to_string())?,
        };
        Some((layer, from_origin(map, start, pos)))
    }
}

/// A point of a map whose origin is at `start` on the picture.
fn from_origin(map: MapId, start: [f64; 3], pos: [f64; 3]) -> [f64; 3] {
    let scale = if map == HUB { HUB_SCALE } else { 1.0 };
    [
        start[0] + pos[0] * scale,
        start[1] + pos[1],
        start[2] - pos[2] * scale,
    ]
}

/// The map layer a point lies on.
pub fn layer(map: MapId, dlc: bool) -> Layer {
    match map.0[0] {
        _ if dlc => Layer::Dlc,
        UNDERGROUND_AREA => Layer::Underground,
        _ => Layer::Surface,
    }
}

/// Offsets between maps from `WorldMapLegacyConvParam`.
#[derive(Default)]
pub struct Conversions {
    links: HashMap<MapId, Vec<(MapId, [f64; 3])>>,
    /// Where the origin of Roundtable Hold is on the picture.
    hub: Option<[f64; 3]>,
}

impl Conversions {
    /// Origins of all maps that have a path to the picture.
    pub fn origins(&self) -> Origins {
        let maps = self
            .links
            .keys()
            .filter(|m| !matches!(m.0[0], BASE_WORLD | DLC_WORLD));
        let start = |map: &MapId| {
            let place = self.place(*map, [0.0; 3])?;
            Some((map.to_string(), (layer(*map, place.dlc), place.pos)))
        };
        Origins(maps.filter_map(start).collect())
    }

    /// Point `from.1` of map `from.0` coincides with point `to.1` of map `to.0`.
    /// Order matters: for maps with several places in the world the right one is listed first.
    pub fn add(&mut self, from: (MapId, [f64; 3]), to: (MapId, [f64; 3])) {
        let shift = [0, 1, 2].map(|i| to.1[i] - from.1[i]);
        self.links.entry(from.0).or_default().push((to.0, shift));
        // Deeproot Depths and the Stone Platform are only listed as targets.
        let back = shift.map(|v| -v);
        self.links.entry(to.0).or_default().push((from.0, back));
    }

    /// Puts Roundtable Hold where the game draws it: its point `inside` is at `to` in the world.
    pub fn move_hub(&mut self, inside: [f64; 3], to: (MapId, [f64; 3])) {
        let Some(at) = self.place(to.0, to.1) else {
            return;
        };
        let back = from_origin(HUB, [0.0; 3], inside);
        self.hub = Some([0, 1, 2].map(|i| at.pos[i] - back[i]));
    }

    /// Spot on the picture; `None` if the map isn't linked to anything.
    pub fn place(&self, map: MapId, pos: [f64; 3]) -> Option<MapPlace> {
        if let Some(start) = self.hub.filter(|_| map == HUB) {
            return Some(MapPlace {
                dlc: false,
                pos: from_origin(map, start, pos),
            });
        }
        // Breadth-first: a short chain is more accurate, and visited maps stop it going in circles.
        let mut queue = VecDeque::from([(map, pos)]);
        let mut seen = HashSet::from([map]);
        while let Some((map, pos)) = queue.pop_front() {
            let [area, grid_x, grid_z] = map.0;
            if area == BASE_WORLD || area == DLC_WORLD {
                let x = f64::from(grid_x) * CELL + pos[0];
                let z = f64::from(grid_z) * CELL + pos[2];
                return Some(MapPlace {
                    dlc: area == DLC_WORLD,
                    pos: [x - MAP_LEFT, pos[1], MAP_TOP - z],
                });
            }
            for (next, shift) in self.links.get(&map).into_iter().flatten() {
                if seen.insert(*next) {
                    queue.push_back((*next, [0, 1, 2].map(|i| pos[i] + shift[i])));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZERO: [f64; 3] = [0.0; 3];

    fn map(area: u8, x: u8, z: u8) -> MapId {
        MapId([area, x, z])
    }

    #[test]
    fn open_world_needs_no_table() {
        let place = Conversions::default().place(map(60, 42, 36), [-41.0, 91.0, 79.0]);
        let pos = [
            42.0 * 256.0 - 41.0 - 7042.0,
            91.0,
            16511.0 - 36.0 * 256.0 - 79.0,
        ];
        assert_eq!(place, Some(MapPlace { dlc: false, pos }));
        let dlc = Conversions::default().place(map(61, 46, 40), ZERO);
        assert!(dlc.unwrap().dlc);
        assert_eq!(map(60, 42, 36).to_string(), "m60_42_36_00");
    }

    #[test]
    fn origins_give_the_same_places_as_the_table() {
        let mut table = Conversions::default();
        table.add((map(12, 1, 0), [10.0, 1.0, 0.0]), (map(60, 38, 46), ZERO));
        table.add((map(40, 0, 0), ZERO), (map(61, 46, 40), [1.0, 2.0, 3.0]));
        let origins = table.origins();
        let pos = [5.0, 6.0, 7.0];
        for (id, layer) in [
            (map(12, 1, 0), Layer::Underground),
            (map(40, 0, 0), Layer::Dlc),
            (map(60, 42, 36), Layer::Surface),
            (map(61, 42, 36), Layer::Dlc),
        ] {
            let place = table.place(id, pos).unwrap();
            assert_eq!(origins.place(id, pos), Some((layer, place.pos)));
        }
        assert_eq!(origins.place(map(18, 0, 0), pos), None);
    }

    #[test]
    fn hub_is_moved_and_spread_out() {
        let mut table = Conversions::default();
        table.add((HUB, [-300.0, -20.0, -290.0]), (map(60, 40, 35), ZERO));
        table.move_hub(
            [-300.0, -20.0, -290.0],
            (map(60, 35, 32), [10.0, 66.0, 20.0]),
        );
        let center = table.place(map(60, 35, 32), [10.0, 66.0, 20.0]).unwrap();
        assert_eq!(table.place(HUB, [-300.0, -20.0, -290.0]), Some(center));
        // Ten steps east and five north of the table.
        let person = table.place(HUB, [-290.0, -19.0, -285.0]).unwrap().pos;
        let [x, y, z] = center.pos;
        assert_eq!(person, [x + 60.0, y + 1.0, z - 30.0]);
        // A position from a save lands on the same spot.
        let saved = table.origins().place(HUB, [-290.0, -19.0, -285.0]);
        assert_eq!(saved, Some((Layer::Surface, person)));
    }

    #[test]
    fn chains_work_both_ways_and_add_up() {
        let mut table = Conversions::default();
        table.add((map(12, 1, 0), [10.0, 1.0, 0.0]), (map(12, 3, 0), ZERO));
        table.add((map(12, 1, 0), ZERO), (map(60, 38, 46), [5.0, 2.0, 7.0]));
        let direct = table.place(map(60, 38, 46), [16.0, 4.0, 9.0]);
        assert_eq!(table.place(map(12, 3, 0), [1.0, 1.0, 2.0]), direct);
    }

    #[test]
    fn first_row_wins_and_loops_end() {
        let mut table = Conversions::default();
        table.add((map(13, 0, 0), ZERO), (map(60, 51, 43), ZERO));
        table.add((map(13, 0, 0), ZERO), (map(60, 54, 53), ZERO));
        let first = table.place(map(60, 51, 43), ZERO);
        assert_eq!(table.place(map(13, 0, 0), ZERO), first);

        table.add((map(37, 0, 0), ZERO), (map(37, 2, 0), ZERO));
        table.add((map(37, 2, 0), ZERO), (map(37, 0, 0), ZERO));
        assert_eq!(
            table.place(map(37, 0, 0), ZERO),
            None,
            "no path to the layer"
        );
    }
}
