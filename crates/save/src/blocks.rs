use std::{collections::HashMap, path::Path};

use crate::{Error, Result};

/// Block number (`flag / 1000`) -> its place in the flag area, 125 bytes each.
/// The table is built by `extract flags`. For blocks it lacks there is no data.
#[derive(Default)]
pub struct BlockTable(HashMap<u32, u32>);

impl BlockTable {
    pub fn load(path: &Path) -> Result<Self> {
        Self::from_json(&std::fs::read_to_string(path)?)
    }

    pub fn from_json(json: &str) -> Result<Self> {
        serde_json::from_str(json).map(Self).map_err(Error::Table)
    }

    /// Known block numbers, ascending.
    pub(crate) fn blocks(&self) -> Vec<u32> {
        let mut blocks: Vec<u32> = self.0.keys().copied().collect();
        blocks.sort_unstable();
        blocks
    }

    pub(crate) fn place(&self, block: u32) -> Option<u32> {
        self.0.get(&block).copied()
    }
}
