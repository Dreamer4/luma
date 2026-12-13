//! EXIF metadata for the info display and embedded JPEG thumbnails.

use super::Thumb;
use exif::{In, Tag, Value};
use image::metadata::Orientation;
use std::io::Cursor;

pub fn read(bytes: &[u8]) -> Vec<(String, String)> {
    let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) else {
        return Vec::new();
    };
    let wanted = [
        (Tag::Model, "Camera"),
        (Tag::LensModel, "Lens"),
        (Tag::FocalLength, "Focal length"),
        (Tag::FNumber, "Aperture"),
        (Tag::ExposureTime, "Exposure"),
        (Tag::PhotographicSensitivity, "ISO"),
        (Tag::DateTimeOriginal, "Taken"),
    ];
    wanted
        .iter()
        .filter_map(|(tag, label)| {
            let field = exif.get_field(*tag, In::PRIMARY)?;
            let text = field.display_value().with_unit(&exif).to_string();
            let text = text.trim().trim_matches('"').to_string();
            (!text.is_empty()).then(|| (label.to_string(), text))
        })
        .collect()
}

/// Decode the EXIF-embedded JPEG thumbnail if it is large enough for `size`.
pub fn embedded_thumbnail(bytes: &[u8], size: u32) -> Option<Thumb> {
    // Only JPEG files carry usable embedded thumbnails.
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let exif = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()?;
    let offset = match &exif.get_field(Tag::JPEGInterchangeFormat, In::THUMBNAIL)?.value {
        Value::Long(v) => *v.first()? as usize,
        _ => return None,
    };
    let len = match &exif.get_field(Tag::JPEGInterchangeFormatLength, In::THUMBNAIL)?.value {
        Value::Long(v) => *v.first()? as usize,
        _ => return None,
    };
    let buf = exif.buf();
    let data = buf.get(offset..offset.checked_add(len)?)?;
    let mut img = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).ok()?;
    if img.width().max(img.height()) < size * 3 / 4 {
        return None;
    }
    let orientation = exif
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .and_then(|v| Orientation::from_exif(v as u8))
        .unwrap_or(Orientation::NoTransforms);
    img.apply_orientation(orientation);
    let rgba = img.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some(Thumb { width, height, rgba: rgba.into_raw() })
}
