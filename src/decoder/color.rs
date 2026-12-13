//! ICC color management: convert embedded profiles to sRGB (the display space we assume).

use moxcms::{ColorProfile, Layout, TransformExecutor, TransformOptions};

/// Returns true if pixels were converted. Skips profiles that are already sRGB-like
/// and silently leaves pixels untouched if the profile cannot be used.
pub fn to_srgb_in_place(icc: &[u8], rgba: &mut [u8]) -> bool {
    if icc.is_empty() || looks_like_srgb(icc) {
        return false;
    }
    let Ok(src) = ColorProfile::new_from_slice(icc) else { return false };
    let dst = ColorProfile::new_srgb();
    let Ok(transform) = src.create_transform_8bit(Layout::Rgba, &dst, Layout::Rgba, TransformOptions::default())
    else {
        return false;
    };
    let mut out = vec![0u8; rgba.len()];
    if transform.transform(rgba, &mut out).is_err() {
        return false;
    }
    // Preserve the original alpha channel exactly.
    for (o, i) in out.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        o[3] = i[3];
    }
    rgba.copy_from_slice(&out);
    true
}

fn looks_like_srgb(icc: &[u8]) -> bool {
    // The profile description of nearly every sRGB profile contains "sRGB".
    icc.windows(4).take(4096).any(|w| w == b"sRGB")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_profile_leaves_pixels_untouched() {
        let mut px = vec![10, 20, 30, 255];
        assert!(!to_srgb_in_place(&[1, 2, 3, 4], &mut px));
        assert_eq!(px, vec![10, 20, 30, 255]);
    }

    #[test]
    fn display_p3_converts_to_srgb() {
        let p3 = ColorProfile::new_display_p3().encode().unwrap();
        let mut px = vec![255, 0, 0, 255, 128, 128, 128, 200];
        assert!(to_srgb_in_place(&p3, &mut px));
        // Saturated P3 red is outside sRGB and clips to (255, ~0, ~0).
        assert_eq!(px[0], 255);
        assert_eq!(px[7], 200, "alpha preserved");
    }
}
