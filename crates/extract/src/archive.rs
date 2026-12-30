//! Reads single files straight from the game archives
//! (`Data*.bhd` + `.bdt`) without unpacking everything.
//!
//! The game is only opened for reading. Keys are taken from the same copy's `eldenring.exe`, as the
//! game itself does, so the repository contains none.

use std::{
    collections::HashMap,
    fs::File,
    io,
    path::{Path, PathBuf},
};

use aes::{
    Aes128, Aes256,
    cipher::{Array, BlockCipherDecrypt, KeyInit},
};
use base64::Engine as _;
use num_bigint::BigUint;
use rayon::prelude::*;

use crate::{
    Result, bail,
    bytes::Bytes,
    dcx::{self, Oodle},
    files,
};

/// Does the game folder contain the DLC?
pub fn has_dlc(folder: &Path) -> bool {
    ["DLC.bhd", "DLC.bdt"]
        .iter()
        .all(|name| folder.join(name).is_file())
}

const ARCHIVES: [&str; 5] = ["Data0", "Data1", "Data2", "Data3", "DLC"];
/// Last part of a map name: 256, 512 and 1024 m tiles, then the same after a world event. There is
/// also `_99`, but it has no objects of its own.
const VERSIONS: [u8; 6] = [0, 1, 2, 10, 11, 12];
const RSA_BLOCK: usize = 256;

struct Entry {
    archive: usize,
    offset: u64,
    /// Size in the archive, padded for the cipher.
    padded: usize,
    size: usize,
    key: Option<[u8; 16]>,
    encrypted: Vec<(usize, usize)>,
}

pub struct Game {
    pub folder: PathBuf,
    /// Is there a DLC archive? Without it the DLC parts are skipped.
    pub dlc: bool,
    data: Vec<File>,
    entries: HashMap<u64, Entry>,
    exe: Vec<u8>,
    oodle: Oodle,
}

impl Game {
    pub fn open(folder: &Path) -> Result<Self> {
        let exe = files::read(&folder.join("eldenring.exe"))?;
        let keys = rsa_keys(&exe);
        let mut entries = HashMap::new();
        let mut data = vec![];
        let dlc = has_dlc(folder);
        for name in ARCHIVES {
            if name == "DLC" && !dlc {
                continue;
            }
            let header = files::read(&folder.join(format!("{name}.bhd")))?;
            let Some(header) = keys.iter().find_map(|key| decrypt_header(&header, key)) else {
                bail!("{name}.bhd: no key in eldenring.exe fits");
            };
            read_header(&header, data.len(), &mut entries)?;
            data.push(files::open(&folder.join(format!("{name}.bdt")))?);
        }
        Ok(Self {
            folder: folder.into(),
            dlc,
            data,
            entries,
            exe,
            oodle: Oodle::load(folder)?,
        })
    }

    fn entry(&self, path: &str) -> Result<&Entry> {
        match self.entries.get(&hash(path)) {
            Some(entry) => Ok(entry),
            None => bail!("no {path} in the game archives"),
        }
    }

    pub fn exe(&self) -> &[u8] {
        &self.exe
    }

    /// All `mAA_BB_CC_DD` maps with an object file, in
    /// name order. Archives hold no names, so we probe.
    pub fn maps(&self) -> Vec<String> {
        (10..=61u32)
            .into_par_iter()
            .flat_map_iter(|area| (0..10_000).map(move |cell| (area, cell / 100, cell % 100)))
            .flat_map_iter(|(area, x, z)| {
                VERSIONS.map(move |v| format!("m{area}_{x:02}_{z:02}_{v:02}"))
            })
            .filter(|map| self.has(&msb_path(map)))
            .collect()
    }

    pub fn has(&self, path: &str) -> bool {
        self.entries.contains_key(&hash(path))
    }

    /// A game file as is. Path with forward slashes from the root: `/menu/...`.
    pub fn raw(&self, path: &str) -> Result<Vec<u8>> {
        self.part(path, 0, self.entry(path)?.size)
    }

    /// A piece of a file: some are over a gigabyte.
    pub fn part(&self, path: &str, start: usize, len: usize) -> Result<Vec<u8>> {
        const BLOCK: usize = 16;
        let entry = self.entry(path)?;
        let end = start.checked_add(len).filter(|end| *end <= entry.padded);
        let Some(end) = end else {
            bail!("{path}: {start}+{len} is past the end of the file");
        };
        // The cipher works on whole blocks.
        let from = start / BLOCK * BLOCK;
        let to = end.next_multiple_of(BLOCK).min(entry.padded);
        let mut data = vec![0; to - from];
        let mut done = 0;
        while done < data.len() {
            let place = entry.offset + (from + done) as u64;
            let read = read_at(&self.data[entry.archive], &mut data[done..], place)?;
            if read == 0 {
                bail!("{path}: the archive ends too early");
            }
            done += read;
        }
        if let Some(key) = &entry.key {
            let cipher = Aes128::new(&Array::from(*key));
            for range in &entry.encrypted {
                let (first, last) = (range.0.max(from), range.1.min(to));
                if first < last {
                    let part = &mut data[first - from..last - from];
                    for block in part.as_chunks_mut::<BLOCK>().0 {
                        cipher.decrypt_block(block.into());
                    }
                }
            }
        }
        data.truncate(end - from);
        data.drain(..start - from);
        Ok(data)
    }

    /// A game file, decompressed if it was compressed.
    pub fn file(&self, path: &str) -> Result<Vec<u8>> {
        self.unpack(self.raw(path)?)
    }

    pub fn unpack(&self, data: Vec<u8>) -> Result<Vec<u8>> {
        dcx::unpack(data, &self.oodle)
    }

    pub fn version(&self) -> Option<String> {
        version(&self.exe)
    }

    /// Game params: `regulation.bin` is a separate file encrypted with its own key.
    pub fn regulation(&self) -> Result<Vec<u8>> {
        let data = files::read(&self.folder.join("regulation.bin"))?;
        let blocks = data.as_chunks::<16>().0;
        let [iv, first, ..] = blocks else {
            bail!("regulation.bin is empty");
        };
        // The right key is recognised by its result: the first block must start with `DCX`.
        let key = self
            .exe
            .par_chunks_exact(16)
            .enumerate()
            .find_map_first(|(i, _)| {
                let key: [u8; 32] = self.exe.get(i * 16..i * 16 + 32)?.try_into().ok()?;
                let mut block = *first;
                Aes256::new(&key.into()).decrypt_block((&mut block).into());
                (0..4)
                    .all(|i| block[i] ^ iv[i] == b"DCX\0"[i])
                    .then_some(key)
            });
        let Some(key) = key else {
            bail!("no key for regulation.bin in eldenring.exe");
        };
        let cipher = Aes256::new(&key.into());
        let plain = blocks
            .windows(2)
            .flat_map(|pair| {
                let mut block = pair[1];
                cipher.decrypt_block((&mut block).into());
                std::array::from_fn::<u8, 16, _>(|i| block[i] ^ pair[0][i])
            })
            .collect();
        self.unpack(plain)
    }
}

/// Reads at an offset without a shared position, so threads don't get in each other's way.
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    #[cfg(windows)]
    return std::os::windows::fs::FileExt::seek_read(file, buffer, offset);
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_at(file, buffer, offset);
}

/// Version of `eldenring.exe` without reading the whole file:
/// it's in the resources, a fraction of a percent of 87 MB.
pub fn file_version(exe: &Path) -> Option<String> {
    let file = File::open(exe).ok()?;
    let mut head = vec![0; 4096];
    let read = read_at(&file, &mut head, 0).ok()?;
    head.truncate(read);
    let Some((at, size)) = resources(&head) else {
        return version(&std::fs::read(exe).ok()?);
    };
    let mut part = vec![0; size];
    let mut read = 0;
    while read < size {
        match read_at(&file, &mut part[read..], at + read as u64) {
            Ok(0) | Err(_) => return None,
            Ok(more) => read += more,
        }
    }
    version(&part)
}

/// Offset and size of the resource section, from the program header.
fn resources(head: &[u8]) -> Option<(u64, usize)> {
    let head = Bytes(head);
    let pe = head.u32(0x3c).ok()? as usize;
    if head.slice(pe, 4).ok()? != b"PE\0\0" {
        return None;
    }
    let count = head.u16(pe + 6).ok()?;
    let first = pe + 24 + usize::from(head.u16(pe + 20).ok()?);
    let mut sections = (0..usize::from(count)).map(|i| first + 40 * i);
    let section =
        sections.find(|&at| head.slice(at, 8).is_ok_and(|name| name == b".rsrc\0\0\0"))?;
    let part = |at| head.u32(section + at).ok();
    Some((part(20)?.into(), part(16)? as usize))
}

/// Version from the properties of `eldenring.exe`.
fn version(exe: &[u8]) -> Option<String> {
    // Start of VS_FIXEDFILEINFO, followed by the struct version and the file version.
    const SIGNATURE: [u8; 8] = [0xBD, 0x04, 0xEF, 0xFE, 0, 0, 1, 0];
    let at = exe.windows(8).rposition(|w| w == SIGNATURE)?;
    let part = |i: usize| Bytes(exe).u16(at + 8 + i).ok();
    Some(format!(
        "{}.{}.{}.{}",
        part(2)?,
        part(0)?,
        part(6)?,
        part(4)?
    ))
}

pub fn msb_path(map: &str) -> String {
    format!("/map/mapstudio/{map}.msb.dcx")
}

/// The archive stores no file names, only these hashes.
fn hash(path: &str) -> u64 {
    path.to_lowercase().bytes().fold(0, |hash: u64, c| {
        hash.wrapping_mul(0x85).wrapping_add(c.into())
    })
}

/// RSA public keys (modulus and exponent) from PEM text blocks.
fn rsa_keys(exe: &[u8]) -> Vec<(BigUint, BigUint)> {
    const BEGIN: &[u8] = b"-----BEGIN RSA PUBLIC KEY-----";
    exe.windows(BEGIN.len())
        .enumerate()
        .filter(|(_, w)| *w == BEGIN)
        .filter_map(|(at, _)| {
            let text: Vec<u8> = exe[at + BEGIN.len()..]
                .iter()
                .copied()
                .take_while(|c| *c != b'-')
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            let der = base64::engine::general_purpose::STANDARD
                .decode(text)
                .ok()?;
            // SEQUENCE { INTEGER of 257 bytes with a leading zero, INTEGER }
            let modulus = der.windows(5).position(|w| w == [2, 0x82, 1, 1, 0])? + 5;
            let exponent = der.get(modulus + RSA_BLOCK..)?;
            Some((
                BigUint::from_bytes_be(&der[modulus..modulus + RSA_BLOCK]),
                BigUint::from_bytes_be(exponent.get(2..)?),
            ))
        })
        .collect()
}

fn decrypt_header(data: &[u8], (modulus, exponent): &(BigUint, BigUint)) -> Option<Vec<u8>> {
    let decrypt = |block: &[u8]| {
        let plain = BigUint::from_bytes_be(block)
            .modpow(exponent, modulus)
            .to_bytes_be();
        // Each block yields one byte less than it takes.
        let mut out = vec![0; (RSA_BLOCK - 1).saturating_sub(plain.len())];
        out.extend(plain);
        out
    };
    let first = decrypt(data.get(..RSA_BLOCK)?);
    first
        .starts_with(b"BHD5")
        .then(|| data.par_chunks(RSA_BLOCK).flat_map_iter(decrypt).collect())
}

fn read_header(data: &[u8], archive: usize, entries: &mut HashMap<u64, Entry>) -> Result<()> {
    let data = Bytes(data);
    let (buckets, table) = (data.u32(0x10)? as usize, data.u32(0x14)? as usize);
    for bucket in 0..buckets {
        let count = data.u32(table + bucket * 8)? as usize;
        let start = data.u32(table + bucket * 8 + 4)? as usize;
        for at in (0..count).map(|i| start + i * 40) {
            let key_at = data.u64(at + 32)? as usize;
            let mut encrypted = vec![];
            if key_at != 0 {
                for range in 0..data.u32(key_at + 16)? as usize {
                    let start = data.u64(key_at + 20 + range * 16)?;
                    let end = data.u64(key_at + 28 + range * 16)?;
                    // An empty range is stored as -1.
                    if start != u64::MAX && start < end {
                        encrypted.push((start as usize, end as usize));
                    }
                }
            }
            let (padded, size) = (data.u32(at + 8)? as usize, data.u32(at + 12)? as usize);
            entries.insert(
                data.u64(at)?,
                Entry {
                    archive,
                    offset: data.u64(at + 16)?,
                    padded,
                    // Compressed files don't record their real size.
                    size: if size == 0 { padded } else { size },
                    key: (key_at != 0).then(|| data.array(key_at)).transpose()?,
                    encrypted,
                },
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_ignores_case() {
        assert_eq!(hash("/a"), u64::from(b'/') * 0x85 + u64::from(b'a'));
        assert_eq!(hash("/Menu/X"), hash("/menu/x"));
    }
}
