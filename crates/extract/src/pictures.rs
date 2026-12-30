//! Pictures: the game's BC7-compressed `DDS` in, our lossless WebP out.

use std::path::Path;

use image::{ExtendedColorType, RgbaImage, codecs::webp::WebPEncoder};

use crate::{Result, bail, bytes::Bytes, files};

/// Lossless WebP is a fifth smaller than PNG and reads just as fast.
pub fn save(path: &Path, image: &RgbaImage) -> Result<()> {
    let mut file = vec![];
    let encoder = WebPEncoder::new_lossless(&mut file);
    let (width, height) = image.dimensions();
    if image.pixels().all(|p| p[3] == 255) {
        let rgb: Vec<u8> = image.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
        encoder.encode(&rgb, width, height, ExtendedColorType::Rgb8)?;
    } else {
        encoder.encode(image, width, height, ExtendedColorType::Rgba8)?;
    }
    files::write(path, file)
}

/// The most detailed mip level.
pub fn decode(dds: &[u8]) -> Result<RgbaImage> {
    const DATA: usize = 148;
    const BC7: u32 = 98;
    let bytes = Bytes(dds);
    let (height, width) = (bytes.u32(12)?, bytes.u32(16)?);
    if bytes.slice(84, 4)? != b"DX10" || bytes.u32(128)? != BC7 || width % 4 != 0 || height % 4 != 0
    {
        bail!("unexpected picture format: {width}x{height}");
    }
    let pitch = width as usize * 4;
    let mut pixels = vec![0; pitch * height as usize];
    let blocks = bytes
        .slice(DATA, (width * height) as usize)?
        .as_chunks::<16>()
        .0;
    let across = width as usize / 4;
    for (i, block) in blocks.iter().enumerate() {
        let (x, y) = (i % across * 4, i / across * 4);
        bcdec_rs::bc7(block, &mut pixels[y * pitch + x * 4..], pitch);
    }
    RgbaImage::from_raw(width, height, pixels).ok_or_else(|| "wrong picture size".into())
}
