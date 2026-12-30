//! Containers, texts and param tables.

use std::collections::BTreeMap;

use crate::{Result, bail, bytes::Bytes};

pub struct Packed {
    pub name: String,
    /// Position and size of the data; for `BHF4` it's a position in the adjacent `.bdt`.
    pub offset: usize,
    pub size: usize,
}

impl Packed {
    pub fn data<'a>(&self, container: &'a [u8]) -> Result<&'a [u8]> {
        Bytes(container).slice(self.offset, self.size)
    }
}

/// File list of a `BND4` or a `BHF4` header (the data is then in a separate file).
pub fn container(data: &[u8]) -> Result<Vec<Packed>> {
    if !data.starts_with(b"BND4") && !data.starts_with(b"BHF4") {
        bail!("neither BND4 nor BHF4");
    }
    let bytes = Bytes(data);
    let entry_size = bytes.u64(0x20)? as usize;
    // All the game files we need are of one kind: size before and after compression, id, name.
    if entry_size != 0x24 {
        bail!("container entry of {entry_size:#x} bytes instead of 0x24");
    }
    (0..bytes.u32(0x0C)? as usize)
        .map(|i| {
            let at = 0x40 + i * entry_size;
            Ok(Packed {
                name: bytes.text(bytes.u32(at + 0x20)? as usize)?,
                size: bytes.u64(at + 0x08)? as usize,
                offset: bytes.u32(at + 0x18)? as usize,
            })
        })
        .collect()
}

/// Container file by the end of its name.
pub fn find<'a>(data: &'a [u8], name: &str) -> Result<&'a [u8]> {
    match container(data)?.iter().find(|f| f.name.ends_with(name)) {
        Some(file) => file.data(data),
        None => bail!("no {name} in the container"),
    }
}

/// `FMG` strings: id -> text.
pub fn texts(data: &[u8]) -> Result<BTreeMap<u32, String>> {
    let bytes = Bytes(data);
    if bytes.u8(2)? != 2 {
        bail!("unknown FMG version");
    }
    let offsets = bytes.u64(0x18)? as usize;
    let mut texts = BTreeMap::new();
    for group in 0..bytes.u32(0x0C)? as usize {
        let at = 0x28 + group * 16;
        let (first, start, end) = (bytes.u32(at)?, bytes.u32(at + 4)?, bytes.u32(at + 8)?);
        for id in start..=end {
            let place = bytes.u64(offsets + (first + id - start) as usize * 8)? as usize;
            if place != 0 {
                texts.insert(id, bytes.text(place)?);
            }
        }
    }
    Ok(texts)
}

/// `PARAM` rows: id and fields.
pub fn rows(data: &[u8]) -> Result<Vec<(u32, Bytes<'_>)>> {
    let bytes = Bytes(data);
    (0..bytes.u16(0x0A)? as usize)
        .map(|i| {
            let at = 0x40 + i * 24;
            let row = bytes.0.get(bytes.u64(at + 8)? as usize..).unwrap_or(&[]);
            Ok((bytes.u32(at)?, Bytes(row)))
        })
        .collect()
}

/// A command from an `EMEVD` event script: bank, number and arguments.
pub struct Instruction<'a> {
    pub code: (u32, u32),
    pub args: Bytes<'a>,
}

/// All commands of all events in the file, in order.
pub fn instructions(data: &[u8]) -> Result<Vec<Instruction<'_>>> {
    if !data.starts_with(b"EVD\0") {
        bail!("not an EMEVD");
    }
    let bytes = Bytes(data);
    let offset = |at| bytes.u64(at).map(|v| v as usize);
    let (count, table, args) = (offset(0x20)?, offset(0x28)?, offset(0x78)?);
    (0..count)
        .map(|i| {
            let at = table + i * 0x20;
            let len = offset(at + 8)?;
            let args = if len == 0 {
                &[][..]
            } else {
                bytes.slice(args + bytes.u32(at + 16)? as usize, len)?
            };
            Ok(Instruction {
                code: (bytes.u32(at)?, bytes.u32(at + 4)?),
                args: Bytes(args),
            })
        })
        .collect()
}

/// An `EMEVD` event: commands and the places where a call substitutes its arguments.
#[derive(Clone)]
pub struct Event {
    pub code: Vec<((u32, u32), Vec<u8>)>,
    /// Command, offset in its arguments, offset in the call's arguments, size.
    params: Vec<[usize; 4]>,
}

impl Event {
    /// Commands of the event when called with these arguments.
    pub fn call(&self, args: &[u8]) -> Vec<((u32, u32), Vec<u8>)> {
        let mut code = self.code.clone();
        for &[i, target, source, len] in &self.params {
            if let (Some((_, own)), Some(value)) = (
                code.get_mut(i),
                args.get(source..source.saturating_add(len)),
            ) && let Some(place) = own.get_mut(target..target.saturating_add(len))
            {
                place.copy_from_slice(value);
            }
        }
        code
    }
}

/// The file's events by id.
pub fn events(data: &[u8]) -> Result<BTreeMap<u32, Event>> {
    let all = instructions(data)?;
    let bytes = Bytes(data);
    let offset = |at| bytes.u64(at).map(|v| v as usize);
    let (count, table, params) = (offset(0x10)?, offset(0x18)?, offset(0x58)?);
    (0..count)
        .map(|i| {
            let at = table + i * 0x30;
            let first = offset(at + 16)? / 0x20;
            let Some(code) = all.get(first..first.saturating_add(offset(at + 8)?)) else {
                bail!("event commands are past the end of the file");
            };
            let own = params + bytes.u32(at + 32)? as usize;
            let params = (0..offset(at + 24)?)
                .map(|k| {
                    let at = own + k * 0x20;
                    let len = bytes.u32(at + 24)? as usize;
                    Ok([offset(at)?, offset(at + 8)?, offset(at + 16)?, len])
                })
                .collect::<Result<_>>()?;
            let code = code.iter().map(|c| (c.code, c.args.0.to_vec())).collect();
            Ok((bytes.u64(at)? as u32, Event { code, params }))
        })
        .collect()
}

/// Object kind in an `MSB` map.
pub const ENEMY: u32 = 2;
/// An enemy the developers disabled.
pub const DUMMY_ENEMY: u32 = 10;
pub const ASSET: u32 = 13;

/// An object of an `MSB` map.
pub struct Part {
    pub kind: u32,
    /// Unique within the file.
    pub name: String,
    /// Id for scripts, 0 if scripts don't need the object.
    pub entity: u32,
    pub pos: [f64; 3],
    /// `NpcParam` row and talk script, for an enemy or character.
    pub npc: u32,
    pub talk: u32,
}

#[derive(Default)]
pub struct MapFile {
    pub parts: Vec<Part>,
    /// Points and regions that have a script id.
    pub points: Vec<(u32, [f64; 3])>,
    /// Items on the ground and in chests: object index in `parts` and item lot.
    pub treasures: Vec<(Option<usize>, u32)>,
}

pub fn map_file(data: &[u8]) -> Result<MapFile> {
    const TREASURE: u32 = 4;
    if !data.starts_with(b"MSB ") {
        bail!("not an MSB");
    }
    let bytes = Bytes(data);
    let offset = |at| bytes.u64(at).map(|v| v as usize);
    let mut file = MapFile::default();
    // Sections form a chain: offset count, name, record offsets, next section.
    let mut at = 0x10;
    while at != 0 {
        let count = bytes.u32(at + 4)? as usize;
        let Some(records) = count.checked_sub(1) else {
            bail!("empty MSB section");
        };
        let section = bytes.text(offset(at + 8)?)?;
        for i in 0..records {
            let record = offset(at + 16 + i * 8)?;
            let kind = bytes.u32(record + 0x0C)?;
            match section.as_str() {
                "PARTS_PARAM_ST" => {
                    let common = offset(record + 0x60)?;
                    let entity = match common {
                        0 => 0,
                        common => bytes.u32(record + common)?,
                    };
                    let (npc, talk) = if matches!(kind, ENEMY | DUMMY_ENEMY) {
                        let own = record + offset(record + 0x68)?;
                        (bytes.u32(own + 0x0C)?, bytes.u32(own + 0x10)?)
                    } else {
                        (0, 0)
                    };
                    file.parts.push(Part {
                        kind,
                        name: bytes.text(record + offset(record)?)?,
                        entity,
                        pos: [
                            bytes.f32(record + 0x20)?,
                            bytes.f32(record + 0x24)?,
                            bytes.f32(record + 0x28)?,
                        ],
                        npc,
                        talk,
                    });
                }
                "POINT_PARAM_ST" => {
                    let common = offset(record + 0x50)?;
                    if common == 0 {
                        continue;
                    }
                    let id = bytes.u32(record + common + 4)?;
                    if id != 0 {
                        let pos = [
                            bytes.f32(record + 0x14)?,
                            bytes.f32(record + 0x18)?,
                            bytes.f32(record + 0x1c)?,
                        ];
                        file.points.push((id, pos));
                    }
                }
                "EVENT_PARAM_ST" if kind == TREASURE => {
                    let own = record + offset(record + 0x20)?;
                    // A chest without a position has -1 here.
                    let part = usize::try_from(bytes.u32(own + 0x08)?.cast_signed()).ok();
                    file.treasures.push((part, bytes.u32(own + 0x10)?));
                }
                _ => {}
            }
        }
        at = offset(at + 16 + records * 8)?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_puts_its_arguments_into_the_event() {
        let event = Event {
            code: vec![((2003, 4), vec![0; 4]), ((2003, 66), vec![9; 8])],
            params: vec![[0, 0, 4, 4], [1, 4, 0, 4], [1, 4, 100, 4], [7, 0, 0, 4]],
        };
        let code = event.call(&[1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(code[0].1, [2, 0, 0, 0]);
        assert_eq!(
            code[1].1,
            [9, 9, 9, 9, 1, 0, 0, 0],
            "extra substitutions don't break anything"
        );
    }

    #[test]
    fn broken_files_are_errors() {
        assert!(map_file(b"MSB \0\0").is_err());
        assert!(map_file(b"nope").is_err());
        assert!(events(b"EVD\0").is_err());
    }
}
