//! Numbers and strings from game files. Reading past the end is an error, not a panic.

use crate::Result;

#[derive(Clone, Copy)]
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn slice(self, at: usize, len: usize) -> Result<&'a [u8]> {
        at.checked_add(len)
            .and_then(|end| self.0.get(at..end))
            .ok_or_else(|| format!("the file ends too early: {len} bytes at {at:#x}").into())
    }

    pub fn array<const N: usize>(self, at: usize) -> Result<[u8; N]> {
        Ok(self.slice(at, N)?.try_into()?)
    }

    pub fn u8(self, at: usize) -> Result<u8> {
        Ok(self.array::<1>(at)?[0])
    }

    pub fn u16(self, at: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array(at)?))
    }

    pub fn u32(self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array(at)?))
    }

    pub fn u32_be(self, at: usize) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array(at)?))
    }

    pub fn u64(self, at: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array(at)?))
    }

    pub fn f32(self, at: usize) -> Result<f64> {
        Ok(f32::from_le_bytes(self.array(at)?).into())
    }

    /// UTF-16 string up to the zero.
    pub fn text(self, at: usize) -> Result<String> {
        let mut units = vec![];
        loop {
            match self.u16(at + units.len() * 2)? {
                0 => return Ok(String::from_utf16_lossy(&units)),
                unit => units.push(unit),
            }
        }
    }
}
