//! Reads ER0000.sl2 and ER0000.co2. Read only: nothing here may ever write to a save.
//!
//! Slot field order and sizes were checked against ER-Save-Editor (ClayAmore, MIT/Apache-2.0).

mod blocks;
mod error;
mod file;
mod reader;
mod slot;

pub use blocks::BlockTable;
pub use error::{Error, Result};
pub use file::{SaveFile, find, read};
pub use slot::Flags;

use reader::Reader;

const FILES: usize = 12;
const SLOTS: u8 = 10;
const PROFILES_FILE: usize = 10;
const CHECKSUM: usize = 16;
/// One character's entry in the shared list.
const SUMMARY: usize = 0x24C;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Character {
    pub slot: u8,
    pub name: String,
    pub level: u32,
    /// Play time, seconds.
    pub played: u32,
}

/// A save's contents in memory.
pub struct Save {
    data: Vec<u8>,
    files: Vec<std::ops::Range<usize>>,
    /// Repeated in every slot: we use it to check the slot was read correctly.
    steam_id: [u8; 8],
    pub characters: Vec<Character>,
}

impl Save {
    pub fn parse(data: Vec<u8>) -> Result<Self> {
        let mut header = Reader::new(&data);
        if header.take(4).ok() != Some(b"BND4") {
            return Err(Error::NotASave);
        }
        header.skip(8)?;
        if header.u32()? as usize != FILES {
            return Err(Error::NotASave);
        }
        header.skip(0x30)?;
        let mut files = vec![];
        for _ in 0..FILES {
            header.skip(8)?;
            let size = header.u64()? as usize;
            let start = header.u32()? as usize;
            header.skip(12)?;
            let end = start.checked_add(size).ok_or(Error::Truncated)?;
            if end > data.len() || size < CHECKSUM {
                return Err(Error::Truncated);
            }
            files.push(start..end);
        }

        let mut list = Reader::new(checked(&data[files[PROFILES_FILE].clone()])?);
        list.skip(4)?;
        let steam_id = list.array()?;
        list.skip(0x140 + 4)?;
        let menu = list.u32()? as usize;
        list.skip(menu)?;
        let active: [u8; SLOTS as usize] = list.array()?;
        let mut characters = vec![];
        for slot in 0..SLOTS {
            let mut summary = Reader::new(list.take(SUMMARY)?);
            let name = summary.take(0x22)?;
            let level = summary.u32()?;
            let played = summary.u32()?;
            if active[slot as usize] != 0 {
                let name: Vec<u16> = name
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_le_bytes(c))
                    .take_while(|&c| c != 0)
                    .collect();
                characters.push(Character {
                    slot,
                    name: String::from_utf16_lossy(&name),
                    level,
                    played,
                });
            }
        }
        Ok(Self {
            data,
            files,
            steam_id,
            characters,
        })
    }

    /// A character's flags. An error in one slot doesn't stop the others from being read.
    pub fn flags(&self, slot: u8) -> Result<Flags> {
        if !self.characters.iter().any(|c| c.slot == slot) {
            return Err(Error::NoCharacter);
        }
        let file = &self.data[self.files[slot as usize].clone()];
        slot::flags(checked(file)?, &self.steam_id)
    }
}

/// Checks the MD5 at the start and returns the rest.
fn checked(file: &[u8]) -> Result<&[u8]> {
    use md5::{Digest as _, Md5};
    let (sum, body) = file.split_at(CHECKSUM);
    if Md5::digest(body)[..] == *sum {
        Ok(body)
    } else {
        Err(Error::Damaged)
    }
}

#[cfg(test)]
mod tests;
