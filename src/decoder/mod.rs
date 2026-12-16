//! Image decoding. Runs on worker threads only; produces GPU-upload-ready pixel data
//! (premultiplied RGBA8, with a mip chain for still images).

mod color;
mod exif_info;
mod mips;

use crate::image::{AnimFrame, Content, Decoded, ImageMeta};
use image::{
    metadata::Orientation, AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits,
};
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

#[allow(unused_imports)]
pub use mips::build_mips;
use mips::box_resize;

/// Constraints derived from the GPU and the user's memory budgets.
#[derive(Clone, Copy, Debug)]
pub struct DecodeLimits {
    /// Largest texture edge the GPU supports.
    pub max_side: u32,
    /// Largest number of pixels a single still image may occupy on the GPU.
    pub max_pixels: u64,
    /// Largest total size of decoded animation frames.
    pub max_anim_bytes: usize,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self { max_side: 8192, max_pixels: 40_000_000, max_anim_bytes: 256 << 20 }
    }
}

impl DecodeLimits {
    /// Derive limits from the settings and the adapter.
    pub fn new(max_side: u32, vram_budget_mb: u32, ram_budget_mb: u32) -> Self {
        // A mip chain adds ~33%; keep room for at least two resident images.
        let budget = (vram_budget_mb as u64) << 20;
        let max_pixels = (budget as f64 / (4.0 * 4.0 / 3.0) / 2.0) as u64;
        Self {
            max_side: max_side.max(2048),
            max_pixels: max_pixels.max(4_000_000),
            max_anim_bytes: ((ram_budget_mb as usize) << 20) / 2,
        }
    }

    /// Scale factor (<= 1) required for a `w` x `h` image.
    pub fn scale_for(&self, w: u32, h: u32) -> f64 {
        let by_side = self.max_side as f64 / w.max(h) as f64;
        let by_pixels = (self.max_pixels as f64 / (w as f64 * h as f64)).sqrt();
        by_side.min(by_pixels).min(1.0)
    }
}

pub fn decode(path: &Path, limits: &DecodeLimits) -> Result<Decoded, String> {
    let started = std::time::Instant::now();
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read file: {e}"))?;
    tracing::debug!("stage: read {:?}", started.elapsed());
    let md = std::fs::metadata(path).ok();
    let file_size = bytes.len() as u64;
    let modified = md.and_then(|m| m.modified().ok());

    let is_svg = path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("svg")).unwrap_or(false)
        || looks_like_svg(&bytes);

    let mut meta = ImageMeta {
        path: path.to_path_buf(),
        file_size,
        modified,
        format: String::new(),
        width: 0,
        height: 0,
        has_alpha: false,
        frames: 1,
        reduced: false,
        color_managed: false,
        exif: Vec::new(),
    };

    let decoded = if is_svg {
        meta.format = "SVG".into();
        decode_svg(&bytes, path, limits, meta)?
    } else if is_avif(&bytes) {
        meta.format = "AVIF".into();
        decode_avif(&bytes, limits, meta)?
    } else {
        decode_raster(&bytes, limits, meta)?
    };
    tracing::info!(
        "[{} ms] decoded {} ({}x{}, {:.1} MB) in {:?}",
        crate::utils::ms_since_start(),
        path.display(),
        decoded.meta.width,
        decoded.meta.height,
        decoded.byte_size() as f64 / 1048576.0,
        started.elapsed()
    );
    Ok(decoded)
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    t.starts_with("<svg") || (t.starts_with("<?xml") && text.contains("<svg")) || t.starts_with("<!DOCTYPE svg")
}

fn is_avif(bytes: &[u8]) -> bool {
    bytes.len() > 12 && &bytes[4..8] == b"ftyp" && (&bytes[8..12] == b"avif" || &bytes[8..12] == b"avis")
}

fn format_name(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Png => "PNG",
        ImageFormat::Gif => "GIF",
        ImageFormat::WebP => "WebP",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Ico => "ICO",
        _ => "Image",
    }
}

fn image_limits() -> Limits {
    // We enforce our own budgets; the default 512 MB allocation cap would reject big photos.
    Limits::no_limits()
}

fn decode_raster(bytes: &[u8], limits: &DecodeLimits, mut meta: ImageMeta) -> Result<Decoded, String> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let format = reader.format().ok_or_else(|| "Unrecognized image format".to_string())?;
    meta.format = format_name(format).to_string();
    meta.exif = exif_info::read(bytes);

    // Animated formats.
    match format {
        ImageFormat::Gif => {
            let dec = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
            let (w, h) = dec.dimensions();
            let frames: Vec<_> = dec.into_frames().collect::<Result<_, _>>().map_err(|e| e.to_string())?;
            if frames.len() > 1 {
                return finish_animation(frames, (w, h), limits, meta);
            }
            if let Some(f) = frames.into_iter().next() {
                let img = DynamicImage::ImageRgba8(f.into_buffer());
                return finish_still(img, None, limits, meta);
            }
            return Err("GIF contains no frames".into());
        }
        ImageFormat::WebP => {
            let dec = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
            if dec.has_animation() {
                let (w, h) = dec.dimensions();
                let frames: Vec<_> = dec.into_frames().collect::<Result<_, _>>().map_err(|e| e.to_string())?;
                if frames.len() > 1 {
                    return finish_animation(frames, (w, h), limits, meta);
                }
            }
        }
        _ => {}
    }

    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(|e| e.to_string())?;
    decoder.set_limits(image_limits()).map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten();
    let t_dec = std::time::Instant::now();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    tracing::debug!("stage: jpeg/png decode {:?}", t_dec.elapsed());
    let t_o = std::time::Instant::now();
    img.apply_orientation(orientation);
    tracing::debug!("stage: orient {:?}", t_o.elapsed());
    finish_still(img, icc, limits, meta)
}

fn finish_still(
    img: DynamicImage,
    icc: Option<Vec<u8>>,
    limits: &DecodeLimits,
    mut meta: ImageMeta,
) -> Result<Decoded, String> {
    let t_f = std::time::Instant::now();
    let source_has_alpha = img.color().has_alpha();
    let mut rgba = match img {
        // Plain photos (JPEG, most PNG/WebP): convert on several threads.
        DynamicImage::ImageRgb8(rgb) => {
            let (w, h) = rgb.dimensions();
            let data = mips::rgb_to_rgba(rgb.as_raw(), (w as usize) * (h as usize));
            image::RgbaImage::from_raw(w, h, data).ok_or("internal buffer size mismatch")?
        }
        other => other.into_rgba8(),
    };
    if let Some(icc) = icc {
        meta.color_managed = color::to_srgb_in_place(&icc, rgba.as_mut());
    }
    tracing::debug!("stage: to rgba {:?}", t_f.elapsed());
    let (w, h) = rgba.dimensions();
    meta.width = w;
    meta.height = h;
    meta.has_alpha = source_has_alpha && rgba.pixels().any(|p| p.0[3] != 255);

    tracing::debug!("stage: after alpha scan {:?}", t_f.elapsed());
    let scale = limits.scale_for(w, h);
    let (mut tw, mut th) = (w, h);
    let mut data = rgba.into_raw();
    // Premultiply before resampling so semi-transparent edges average correctly.
    if meta.has_alpha {
        mips::premultiply(&mut data);
    }
    if scale < 1.0 {
        tw = ((w as f64 * scale).floor() as u32).max(1);
        th = ((h as f64 * scale).floor() as u32).max(1);
        meta.reduced = true;
        data = box_resize(&data, w, h, tw, th);
    }
    // Only the base level is kept; the GPU generates the mip chain after upload.
    let mips = vec![data];
    Ok(Decoded { meta, tex_width: tw, tex_height: th, content: Content::Still { mips } })
}

fn finish_animation(
    frames: Vec<image::Frame>,
    (w, h): (u32, u32),
    limits: &DecodeLimits,
    mut meta: ImageMeta,
) -> Result<Decoded, String> {
    meta.width = w;
    meta.height = h;
    meta.has_alpha = true;
    let frame_bytes = (w as usize) * (h as usize) * 4;
    let max_frames = (limits.max_anim_bytes / frame_bytes.max(1)).max(2);
    let total = frames.len();
    let mut out = Vec::with_capacity(total.min(max_frames));
    for f in frames.into_iter().take(max_frames) {
        let (n, d) = f.delay().numer_denom_ms();
        let mut ms = if d == 0 { 100 } else { n / d };
        if ms < 20 {
            ms = 100; // Browsers treat 0-10 ms delays as 100 ms.
        }
        let mut rgba = f.into_buffer().into_raw();
        mips::premultiply(&mut rgba);
        out.push(AnimFrame { rgba, delay: Duration::from_millis(ms as u64) });
    }
    if total > out.len() {
        tracing::warn!("animation truncated to {} of {total} frames (memory budget)", out.len());
    }
    meta.frames = out.len();
    Ok(Decoded { meta, tex_width: w, tex_height: h, content: Content::Animated { frames: out } })
}

#[cfg(feature = "avif")]
fn decode_avif(bytes: &[u8], limits: &DecodeLimits, meta: ImageMeta) -> Result<Decoded, String> {
    use avif_decode::{Decoder, Image};
    let dec = Decoder::from_avif(bytes).map_err(|e| format!("AVIF: {e}"))?;
    let img = dec.to_image().map_err(|e| format!("AVIF: {e}"))?;
    let (w, h, rgba): (u32, u32, Vec<u8>) = match img {
        Image::Rgb8(i) => {
            let (w, h) = (i.width(), i.height());
            let mut v = Vec::with_capacity(w * h * 4);
            for p in i.pixels() {
                v.extend_from_slice(&[p.r, p.g, p.b, 255]);
            }
            (w as u32, h as u32, v)
        }
        Image::Rgba8(i) => {
            let (w, h) = (i.width(), i.height());
            let mut v = Vec::with_capacity(w * h * 4);
            for p in i.pixels() {
                v.extend_from_slice(&[p.r, p.g, p.b, p.a]);
            }
            (w as u32, h as u32, v)
        }
        Image::Rgb16(i) => {
            let (w, h) = (i.width(), i.height());
            let mut v = Vec::with_capacity(w * h * 4);
            for p in i.pixels() {
                v.extend_from_slice(&[(p.r >> 8) as u8, (p.g >> 8) as u8, (p.b >> 8) as u8, 255]);
            }
            (w as u32, h as u32, v)
        }
        Image::Rgba16(i) => {
            let (w, h) = (i.width(), i.height());
            let mut v = Vec::with_capacity(w * h * 4);
            for p in i.pixels() {
                v.extend_from_slice(&[(p.r >> 8) as u8, (p.g >> 8) as u8, (p.b >> 8) as u8, (p.a >> 8) as u8]);
            }
            (w as u32, h as u32, v)
        }
        Image::Gray8(i) => {
            let (w, h) = (i.width(), i.height());
            let mut v = Vec::with_capacity(w * h * 4);
            for p in i.pixels() {
                let g = p.value();
                v.extend_from_slice(&[g, g, g, 255]);
            }
            (w as u32, h as u32, v)
        }
        Image::Gray16(i) => {
            let (w, h) = (i.width(), i.height());
            let mut v = Vec::with_capacity(w * h * 4);
            for p in i.pixels() {
                let g = (p.value() >> 8) as u8;
                v.extend_from_slice(&[g, g, g, 255]);
            }
            (w as u32, h as u32, v)
        }
    };
    let buf = image::RgbaImage::from_raw(w, h, rgba).ok_or("AVIF: buffer size mismatch")?;
    let mut meta = meta;
    meta.exif = exif_info::read(bytes);
    finish_still(DynamicImage::ImageRgba8(buf), None, limits, meta)
}

#[cfg(not(feature = "avif"))]
fn decode_avif(_: &[u8], _: &DecodeLimits, _: ImageMeta) -> Result<Decoded, String> {
    Err("This build was compiled without AVIF support".into())
}

#[cfg(feature = "svg")]
fn decode_svg(bytes: &[u8], path: &Path, limits: &DecodeLimits, mut meta: ImageMeta) -> Result<Decoded, String> {
    use resvg::{tiny_skia, usvg};
    let mut opt = usvg::Options::default();
    opt.resources_dir = path.parent().map(|p| p.to_path_buf());
    let fonts = usvg::FontdbResolver::system();
    let resolvers = usvg::Resolvers { font: &fonts, ..Default::default() };
    let tree = usvg::Tree::from_data(bytes, &opt, &resolvers).map_err(|e| format!("SVG: {e}"))?;
    let size = tree.size();
    let (nw, nh) = (size.width().max(1.0), size.height().max(1.0));
    meta.width = nw.round().max(1.0) as u32;
    meta.height = nh.round().max(1.0) as u32;
    meta.has_alpha = true;

    // Rasterize at roughly 2x display size (at least 2048 px on the long edge) so
    // zooming in stays crisp; vector re-rasterization on zoom is not implemented.
    let long = nw.max(nh);
    let mut scale = (2048.0 / long).max(1.0).min(4096.0 / long).max(0.01);
    let cap = limits.scale_for((nw * scale) as u32, (nh * scale) as u32) as f32;
    if cap < 1.0 {
        scale *= cap;
    }
    let (tw, th) = (((nw * scale).round() as u32).max(1), ((nh * scale).round() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(tw, th).ok_or("SVG: invalid size")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(tw as f32 / nw, th as f32 / nh), &mut pixmap.as_mut());
    // tiny-skia pixmaps are already premultiplied RGBA.
    let mips = vec![pixmap.take()];
    Ok(Decoded { meta, tex_width: tw, tex_height: th, content: Content::Still { mips } })
}

#[cfg(not(feature = "svg"))]
fn decode_svg(_: &[u8], _: &Path, _: &DecodeLimits, _: ImageMeta) -> Result<Decoded, String> {
    Err("This build was compiled without SVG support".into())
}

/// Result of a thumbnail job.
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Create a thumbnail whose longest side is `size`. Uses the embedded EXIF thumbnail of
/// JPEGs when possible (orders of magnitude faster than a full decode).
pub fn thumbnail(path: &Path, size: u32) -> Result<Thumb, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if let Some(t) = exif_info::embedded_thumbnail(&bytes, size) {
        return Ok(t);
    }
    let limits = DecodeLimits { max_side: 16384, max_pixels: 120_000_000, max_anim_bytes: 32 << 20 };
    let is_svg = path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("svg")).unwrap_or(false);
    let decoded = if is_svg || is_avif(&bytes) {
        decode(path, &limits)?
    } else {
        // Skip mip generation for thumbnails: decode raster directly.
        let meta = ImageMeta {
            path: path.to_path_buf(),
            file_size: bytes.len() as u64,
            modified: None,
            format: String::new(),
            width: 0,
            height: 0,
            has_alpha: false,
            frames: 1,
            reduced: false,
            color_managed: false,
            exif: Vec::new(),
        };
        decode_for_thumbnail(&bytes, &limits, meta)?
    };
    let (w, h) = (decoded.tex_width, decoded.tex_height);
    let rgba = match decoded.content {
        Content::Still { mut mips } => mips.swap_remove(0),
        Content::Animated { mut frames } => frames.swap_remove(0).rgba,
    };
    shrink_premultiplied(rgba, w, h, size)
}

fn decode_for_thumbnail(bytes: &[u8], limits: &DecodeLimits, meta: ImageMeta) -> Result<Decoded, String> {
    // Same as decode_raster but without computing mips (only level 0 is used).
    let mut d = decode_raster(bytes, limits, meta)?;
    if let Content::Still { mips } = &mut d.content {
        mips.truncate(1);
    }
    Ok(d)
}

fn shrink_premultiplied(rgba: Vec<u8>, w: u32, h: u32, size: u32) -> Result<Thumb, String> {
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("thumbnail buffer mismatch")?;
    let scale = (size as f32 / w.max(h) as f32).min(1.0);
    let (tw, th) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let small = if scale < 1.0 {
        image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    Ok(Thumb { width: tw, height: th, rgba: small.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    fn tmpdir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("luma-dec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn limits_scale() {
        let l = DecodeLimits { max_side: 8192, max_pixels: 40_000_000, max_anim_bytes: 0 };
        assert_eq!(l.scale_for(4000, 3000), 1.0);
        assert!((l.scale_for(16384, 8192) - 0.5).abs() < 1e-9);
        let s = l.scale_for(10000, 10000);
        assert!(s < 0.7 && s > 0.6, "{s}");
    }

    #[test]
    fn png_with_alpha_is_premultiplied_and_has_mips() {
        let d = tmpdir("png");
        let p = d.join("a.png");
        let img: ImageBuffer<Rgba<u8>, _> = ImageBuffer::from_fn(64, 32, |x, _| {
            if x < 32 { Rgba([255, 0, 0, 128]) } else { Rgba([0, 0, 255, 255]) }
        });
        img.save(&p).unwrap();
        let out = decode(&p, &DecodeLimits::default()).unwrap();
        assert_eq!((out.meta.width, out.meta.height), (64, 32));
        assert!(out.meta.has_alpha);
        let Content::Still { mips } = &out.content else { panic!() };
        assert_eq!(mips.len(), 1); // the GPU builds the other levels
        assert_eq!(out.mip_count(), 7); // 64 -> 1
        assert_eq!(mips[0][0..4], [128, 0, 0, 128]); // premultiplied
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn large_image_is_reduced_to_limits() {
        let d = tmpdir("big");
        let p = d.join("big.png");
        ImageBuffer::from_pixel(3000, 2000, Rgba([10u8, 20, 30, 255])).save(&p).unwrap();
        let l = DecodeLimits { max_side: 1000, max_pixels: 10_000_000, max_anim_bytes: 0 };
        let out = decode(&p, &l).unwrap();
        assert!(out.meta.reduced);
        assert_eq!((out.meta.width, out.meta.height), (3000, 2000));
        assert_eq!((out.tex_width, out.tex_height), (1000, 666));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn exif_orientation_is_applied() {
        // 2x1 JPEG-less check: use PNG-independent path via DynamicImage orientation.
        let mut img = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(4, 2, Rgba([1u8, 2, 3, 255])));
        img.apply_orientation(Orientation::Rotate90);
        assert_eq!((img.width(), img.height()), (2, 4));
    }

    #[test]
    fn animated_gif_decodes_all_frames() {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::Frame;
        let d = tmpdir("gif");
        let p = d.join("anim.gif");
        {
            let f = std::fs::File::create(&p).unwrap();
            let mut enc = GifEncoder::new(f);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for c in [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
                let b = ImageBuffer::from_pixel(8, 8, Rgba(c));
                enc.encode_frame(Frame::from_parts(b, 0, 0, image::Delay::from_numer_denom_ms(80, 1))).unwrap();
            }
        }
        let out = decode(&p, &DecodeLimits::default()).unwrap();
        let Content::Animated { frames } = &out.content else { panic!("expected animation") };
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].delay, Duration::from_millis(80));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(feature = "svg")]
    #[test]
    fn svg_rasterizes() {
        let d = tmpdir("svg");
        let p = d.join("a.svg");
        std::fs::write(
            &p,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let out = decode(&p, &DecodeLimits::default()).unwrap();
        assert_eq!((out.meta.width, out.meta.height), (100, 50));
        assert!(out.tex_width >= 2000);
        let Content::Still { mips } = &out.content else { panic!() };
        assert_eq!(mips[0][0..4], [255, 0, 0, 255]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        let d = tmpdir("bad");
        let p = d.join("bad.png");
        std::fs::write(&p, b"definitely not an image").unwrap();
        assert!(decode(&p, &DecodeLimits::default()).is_err());
        assert!(decode(&d.join("missing.png"), &DecodeLimits::default()).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
