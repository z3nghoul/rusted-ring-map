//! Parts of the map picture that stay covered until their map fragment is found, as in the game.

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    Layer, Result,
    map::{MAX_TILE_LEVEL, TILE_PX, TileId},
};

/// Every piece is found: the whole map, as with spoilers on.
pub const ALL: u32 = u32::MAX;

/// A piece of a layer's picture; its bit is the game's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub layer: Layer,
    pub bit: u8,
    /// Ids of markers to find, all of them: the sea between lands needs several fragments.
    pub needs: Vec<String>,
}

/// Bits of a layer's pieces that are found.
pub fn found(pieces: &[Piece], layer: Layer, is_found: impl Fn(&str) -> bool) -> u32 {
    let own = pieces.iter().filter(|p| p.layer == layer);
    own.filter(|p| p.needs.iter().all(|id| is_found(id)))
        .fold(0, |all, p| all | 1 << p.bit)
}

/// Is a spot still covered? `needs`: sets of pieces, any of which shows it.
pub fn covers(needs: &[u32], found: u32) -> bool {
    !needs.is_empty() && needs.iter().all(|set| set & !found != 0)
}

/// How the picture of one most detailed tile depends on the pieces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// Pieces that change this tile. All of them found: the ordinary tile.
    pub full: u32,
    /// Other sets the picture exists for, in the order they lie in the cover files.
    pub masks: Vec<u32>,
}

/// Cells of a layer by position; those that never change aren't here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cells(pub BTreeMap<String, Cell>);

/// File with the list inside the layer's tile folder.
pub const CELLS: &str = "fog.json";

/// Pixels of a cover file that aren't a colour: as on the whole tile, and a hole.
pub const SAME: [u8; 4] = [0; 4];
pub const EMPTY: [u8; 4] = [0, 0, 0, 1];

/// Takes a cell's square from a cover file to its place in the tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patch {
    pub from: [u32; 2],
    pub to: [u32; 2],
    pub side: u32,
}

impl Cells {
    /// An old map has no covers: nothing is hidden on it.
    pub fn read(layer_folder: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&std::fs::read(
            layer_folder.join(CELLS),
        )?)?)
    }

    /// Side of a cell in a tile of this level.
    pub fn side(level: u8) -> u32 {
        TILE_PX >> (MAX_TILE_LEVEL - level)
    }

    /// Cells of a tile that have covers: place in the tile and the cell, row by row.
    /// Cover files follow this order, `TILE_PX / side` squares in a row.
    pub fn of(&self, tile: TileId) -> impl Iterator<Item = ([u32; 2], &Cell)> {
        let side = Self::side(tile.level);
        let across = TILE_PX / side;
        (0..across * across).filter_map(move |i| {
            let [x, y] = [i % across, i / across];
            let id = Self::id(tile.x * across + x, tile.y * across + y);
            Some(([x * side, y * side], self.0.get(&id)?))
        })
    }

    pub fn id(x: u32, y: u32) -> String {
        format!("{x}_{y}")
    }

    /// What to draw over the whole tile when only `found` pieces are known.
    pub fn patches(&self, tile: TileId, found: u32) -> Vec<Patch> {
        let side = Self::side(tile.level);
        let across = TILE_PX / side;
        let mut patches = vec![];
        let mut start = 0;
        for (to, cell) in self.of(tile) {
            // The game always asks for a set that exists.
            let state = found & cell.full;
            if let Some(i) = cell.masks.iter().position(|mask| *mask == state) {
                let i = start + i as u32;
                let from = [i % across * side, i / across * side];
                patches.push(Patch { from, to, side });
            }
            start += cell.masks.len() as u32;
        }
        patches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_opens_when_everything_it_needs_is_found() {
        let piece = |layer, bit, needs: &[&str]| Piece {
            layer,
            bit,
            needs: needs.iter().map(|s| (*s).into()).collect(),
        };
        let pieces = [
            piece(Layer::Surface, 0, &["west"]),
            piece(Layer::Surface, 4, &["west", "east"]),
            piece(Layer::Dlc, 1, &["west"]),
        ];
        assert_eq!(found(&pieces, Layer::Surface, |_| false), 0);
        assert_eq!(found(&pieces, Layer::Surface, |id| id == "west"), 1);
        assert_eq!(found(&pieces, Layer::Surface, |_| true), 0b1_0001);
        assert_eq!(found(&pieces, Layer::Dlc, |_| true), 0b10);
    }

    #[test]
    fn a_spot_is_uncovered_by_any_of_its_sets() {
        assert!(!covers(&[], 0), "never covered");
        assert!(covers(&[0b01, 0b110], 0b010));
        assert!(!covers(&[0b01, 0b110], 0b110));
        assert!(!covers(&[0b01, 0b110], 0b101));
        assert!(!covers(&[0b01], ALL));
    }

    #[test]
    fn patches_follow_the_order_of_the_cover_file() {
        let cell = |full, masks: &[u32]| Cell {
            full,
            masks: masks.to_vec(),
        };
        let cells = Cells(BTreeMap::from([
            ("2_0".into(), cell(0b1, &[0])),
            ("3_0".into(), cell(0b11, &[0, 0b01, 0b10])),
            ("2_1".into(), cell(0b10, &[0])),
            ("9_9".into(), cell(0b1, &[0])),
        ]));
        let tile = TileId {
            level: 5,
            x: 1,
            y: 0,
        };
        let patch = |from, to| Patch {
            from,
            to,
            side: 128,
        };
        // Squares: 2_0 | 3_0 none, 3_0 first | 3_0 second, 2_1.
        assert_eq!(
            cells.patches(tile, 0b01),
            [patch([0, 128], [128, 0]), patch([0, 256], [0, 128])]
        );
        assert_eq!(cells.patches(tile, ALL), []);
        assert_eq!(cells.patches(tile, 0).len(), 3);
        let detailed = TileId {
            level: 6,
            x: 3,
            y: 0,
        };
        let [only] = cells.patches(detailed, 0b10)[..] else {
            panic!("one cell in the most detailed tile");
        };
        assert_eq!((only.from, only.to, only.side), ([0, 512], [0, 0], 256));
    }
}
