//! Image model shared between decoder, cache, renderer and UI.

pub mod view;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug)]
pub struct ImageMeta {
    pub path: PathBuf,
    pub file_size: u64,
    pub modified: Option<SystemTime>,
    pub format: String,
    /// Size of the image as it is displayed (after EXIF orientation), in pixels.
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    pub frames: usize,
    /// True when the image was downscaled to fit GPU limits / the VRAM budget.
    pub reduced: bool,
    pub color_managed: bool,
    pub exif: Vec<(String, String)>,
}

pub struct AnimFrame {
    /// Premultiplied RGBA8.
    pub rgba: Vec<u8>,
    pub delay: Duration,
}

pub enum Content {
    /// Premultiplied RGBA8, level 0 first. Normally only level 0 is present and the GPU
    /// generates the remaining mip levels after upload (see `Decoded::mip_count`).
    Still { mips: Vec<Vec<u8>> },
    Animated { frames: Vec<AnimFrame> },
}

pub struct Decoded {
    pub meta: ImageMeta,
    /// Texture size (equals meta size unless `meta.reduced`).
    pub tex_width: u32,
    pub tex_height: u32,
    pub content: Content,
}

impl Decoded {
    pub fn byte_size(&self) -> usize {
        match &self.content {
            Content::Still { mips } => mips.iter().map(|m| m.len()).sum(),
            Content::Animated { frames } => frames.iter().map(|f| f.rgba.len()).sum(),
        }
    }

    pub fn mip_count(&self) -> u32 {
        match &self.content {
            Content::Still { mips } if mips.len() > 1 => mips.len() as u32,
            // Only the base level is stored: the GPU builds the full chain.
            Content::Still { .. } => 32 - self.tex_width.max(self.tex_height).max(1).leading_zeros(),
            Content::Animated { .. } => 1,
        }
    }
}
