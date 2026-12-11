//! Images attached to a message. Pictures are decoded, shrunk when large, and kept as bytes the
//! UI can preview and the RPC `images` field can carry.

extern crate gpui_kit as gpui;
use std::{path::Path, sync::Arc};

use base64::Engine as _;
use gpui_kit::{Image, ImageFormat};
use omp_rpc::{ImageContent, LitImage};
use serde_json::Map;

/// Longest edge sent to the model; larger pictures only cost tokens.
const MAX_EDGE: u32 = 1568;
/// Files at or under this size and edge are sent untouched.
const KEEP_BYTES: usize = 3_500_000;

pub struct Attachment {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
    pub preview: Arc<Image>,
}

impl Attachment {
    pub fn to_content(&self) -> ImageContent {
        ImageContent {
            r#type: Some(LitImage),
            data: Some(base64::engine::general_purpose::STANDARD.encode(&self.bytes)),
            mime_type: Some(self.mime.to_owned()),
            detail: None,
            url: None,
            provider_file: None,
            extra: Map::new(),
        }
    }
}

/// Rebuild an attachment from an RPC image (for a queued message taken back for editing).
pub fn from_content(content: &ImageContent) -> Result<Attachment, String> {
    let data = content.data.as_deref().ok_or("image has no data")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("image: {e}"))?;
    from_bytes("restored image".into(), bytes)
}

pub fn is_image_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp")
    )
}

pub fn load_path(path: &Path) -> Result<Attachment, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "image".into());
    from_bytes(name, bytes)
}

pub fn from_clipboard(image: &Image) -> Result<Attachment, String> {
    from_bytes("pasted image".into(), image.bytes.clone())
}

fn from_bytes(name: String, bytes: Vec<u8>) -> Result<Attachment, String> {
    let format = image::guess_format(&bytes).map_err(|e| format!("{name}: not a supported image ({e})"))?;
    let decoded = image::load_from_memory_with_format(&bytes, format).map_err(|e| format!("{name}: {e}"))?;
    let (w, h) = (decoded.width(), decoded.height());
    let (mime, gformat, bytes) = if bytes.len() <= KEEP_BYTES && w.max(h) <= MAX_EDGE * 2 && !matches!(format, image::ImageFormat::Gif) {
        match format {
            image::ImageFormat::Jpeg => ("image/jpeg", ImageFormat::Jpeg, bytes),
            image::ImageFormat::WebP => ("image/webp", ImageFormat::Webp, bytes),
            _ => ("image/png", ImageFormat::Png, bytes),
        }
    } else {
        // Re-encode as PNG: shrinks oversized pictures and flattens animated GIFs to their first frame.
        let shrunk = if w.max(h) > MAX_EDGE { decoded.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Lanczos3) } else { decoded };
        let mut out = Vec::new();
        shrunk.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| format!("{name}: {e}"))?;
        ("image/png", ImageFormat::Png, out)
    };
    let preview = Arc::new(Image::from_bytes(gformat, bytes.clone()));
    Ok(Attachment { mime, bytes, preview })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 120, 200, 255]));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn small_images_pass_through_and_big_ones_shrink() {
        let small = png(64, 32);
        let a = from_bytes("a.png".into(), small.clone()).unwrap();
        assert_eq!((a.mime, a.bytes.len()), ("image/png", small.len()));

        let big = from_bytes("b.png".into(), png(4000, 1000)).unwrap();
        let decoded = image::load_from_memory(&big.bytes).unwrap();
        assert_eq!(decoded.width(), MAX_EDGE);
        assert_eq!(decoded.height(), MAX_EDGE / 4);
    }

    #[test]
    fn garbage_is_rejected_and_content_is_base64() {
        assert!(from_bytes("x".into(), b"not an image".to_vec()).is_err());
        let a = from_bytes("a.png".into(), png(2, 2)).unwrap();
        let content = a.to_content();
        assert_eq!(content.mime_type.as_deref(), Some("image/png"));
        let raw = base64::engine::general_purpose::STANDARD.decode(content.data.unwrap()).unwrap();
        assert_eq!(raw, a.bytes);
    }
}
