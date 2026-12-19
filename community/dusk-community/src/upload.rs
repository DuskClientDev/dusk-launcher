//! Upload validation. An image is accepted only when it starts with a known raster signature,
//! decodes within strict dimension and memory limits, and re-encodes to a plain PNG. Re-encoding
//! strips metadata and any trailing payload, so the served file is never the bytes a user sent.

use image::{ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};
use std::io::Cursor;

/// The largest upload accepted, before decoding.
pub const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;
/// The largest width or height in pixels.
pub const MAX_DIMENSION: u32 = 4096;
/// The largest total pixels.
pub const MAX_PIXELS: u64 = 16_000_000;

/// A checked, re-encoded image.
pub struct ProcessedImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// SHA-256 of the uploaded bytes, lowercase hex.
    pub sha256: String,
}

/// SHA-256 as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    crate::model::hex(&digest)
}

fn signature(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ImageFormat::Gif)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::WebP)
    } else {
        None
    }
}

/// Checks and re-encodes an uploaded image. SVG, HTML, executables and unknown formats are
/// refused before a decoder sees them.
pub fn process_image(bytes: &[u8]) -> Result<ProcessedImage, String> {
    if bytes.is_empty() {
        return Err("The image is empty.".into());
    }
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(format!(
            "Images can be at most {} MB.",
            MAX_UPLOAD_BYTES / (1024 * 1024)
        ));
    }
    let format = signature(bytes).ok_or_else(|| "Use a PNG, JPEG, GIF or WebP image.".to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| "That image could not be read. It may be damaged or too large.".to_string())?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return Err("The image has no pixels.".into());
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("That image is too large. Keep it under 16 megapixels.".into());
    }
    let mut png = Cursor::new(Vec::new());
    image
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| "That image could not be saved.".to_string())?;
    Ok(ProcessedImage {
        png: png.into_inner(),
        width,
        height,
        sha256: sha256_hex(bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reencodes_png_and_refuses_other_bytes() {
        let img = image::DynamicImage::new_rgb8(8, 6);
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, ImageFormat::Png).unwrap();
        let p = process_image(&png.into_inner()).unwrap();
        assert_eq!((p.width, p.height), (8, 6));
        assert!(p.png.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(process_image(b"<svg onload=alert(1)>").is_err());
        assert!(process_image(b"not an image at all").is_err());
    }
}
