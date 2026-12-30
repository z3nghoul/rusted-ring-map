//! `DCX` decompression.

use std::{ffi::c_void, path::Path, ptr::null_mut};

use libloading::Library;

use crate::{Result, bail, bytes::Bytes};

type Decompress = unsafe extern "C" fn(
    *const u8,
    i64,
    *mut u8,
    i64,
    i32,
    i32,
    i32,
    *mut c_void,
    i64,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    i64,
    i32,
) -> i64;

/// The decompressor that ships next to the game.
pub struct Oodle(Library);

impl Oodle {
    pub fn load(game: &Path) -> Result<Self> {
        // SAFETY: a library from the game's own folder that needs nothing on load.
        Ok(Self(unsafe {
            Library::new(game.join("oo2core_6_win64.dll"))
        }?))
    }

    fn decompress(&self, data: &[u8], size: usize) -> Result<Vec<u8>> {
        let mut out = vec![0; size];
        // SAFETY: the signature of the Oodle 2.6 function;
        // lengths are real and bounds checking is on.
        let written = unsafe {
            let decompress = self.0.get::<Decompress>(b"OodleLZ_Decompress")?;
            decompress(
                data.as_ptr(),
                data.len() as i64,
                out.as_mut_ptr(),
                size as i64,
                1,
                0,
                0,
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                0,
                3,
            )
        };
        if written != size as i64 {
            bail!("Oodle unpacked {written} bytes instead of {size}");
        }
        Ok(out)
    }
}

pub fn unpack(data: Vec<u8>, oodle: &Oodle) -> Result<Vec<u8>> {
    if !data.starts_with(b"DCX\0") {
        return Ok(data);
    }
    let bytes = Bytes(&data);
    let size = bytes.u32_be(0x1C)? as usize;
    let packed = bytes.slice(0x4C, bytes.u32_be(0x20)? as usize)?;
    match bytes.slice(0x28, 4)? {
        b"KRAK" => oodle.decompress(packed, size),
        b"ZSTD" => Ok(zstd::decode_all(packed)?),
        other => bail!("unknown compression {}", other.escape_ascii()),
    }
}
