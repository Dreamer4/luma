//! Alpha premultiplication and CPU mip-chain generation (2x2 box filter).

pub fn premultiply(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 255 {
            px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
        }
    }
}

/// Area-average (box) downscale of premultiplied RGBA8, multithreaded. Much faster than a
/// general convolution resize and exact for the large reduction factors used for previews.
pub fn box_resize(src: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
    let (w, h, nw, nh) = (w as usize, h as usize, nw as usize, nh as usize);
    let mut out = vec![0u8; nw * nh * 4];
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8);
    let rows_per = nh.div_ceil(threads).max(1);
    let sx = w as f64 / nw as f64;
    let sy = h as f64 / nh as f64;
    std::thread::scope(|scope| {
        for (chunk_idx, chunk) in out.chunks_mut(rows_per * nw * 4).enumerate() {
            scope.spawn(move || {
                let mut acc = vec![0f32; w * 4];
                for (r, dst_row) in chunk.chunks_exact_mut(nw * 4).enumerate() {
                    let y = chunk_idx * rows_per + r;
                    let (y0, y1) = (y as f64 * sy, ((y + 1) as f64 * sy).min(h as f64));
                    acc.iter_mut().for_each(|v| *v = 0.0);
                    let first = y0.floor() as usize;
                    let last = (y1.ceil() as usize).min(h);
                    for i in first..last {
                        let wy = ((i + 1) as f64).min(y1) - (i as f64).max(y0);
                        if wy <= 0.0 {
                            continue;
                        }
                        let wy = wy as f32;
                        let row = &src[i * w * 4..(i + 1) * w * 4];
                        for (a, &p) in acc.iter_mut().zip(row) {
                            *a += p as f32 * wy;
                        }
                    }
                    let norm = 1.0 / ((y1 - y0) as f32);
                    for x in 0..nw {
                        let (x0, x1) = (x as f64 * sx, ((x + 1) as f64 * sx).min(w as f64));
                        let (fx, lx) = (x0.floor() as usize, (x1.ceil() as usize).min(w));
                        let mut sum = [0f32; 4];
                        for i in fx..lx {
                            let wx = (((i + 1) as f64).min(x1) - (i as f64).max(x0)) as f32;
                            if wx <= 0.0 {
                                continue;
                            }
                            for c in 0..4 {
                                sum[c] += acc[i * 4 + c] * wx;
                            }
                        }
                        let n = norm / (x1 - x0) as f32;
                        for c in 0..4 {
                            dst_row[x * 4 + c] = (sum[c] * n + 0.5).min(255.0) as u8;
                        }
                    }
                }
            });
        }
    });
    out
}

/// Build the full mip chain; level 0 is `base` itself (moved, not copied).
pub fn build_mips(base: Vec<u8>, w: u32, h: u32) -> Vec<Vec<u8>> {
    debug_assert_eq!(base.len(), (w * h * 4) as usize);
    let mut levels = vec![base];
    let (mut cw, mut ch) = (w, h);
    while cw > 1 || ch > 1 {
        let nw = (cw / 2).max(1);
        let nh = (ch / 2).max(1);
        let prev = levels.last().unwrap();
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            let y0 = (y * 2).min(ch - 1);
            let y1 = (y * 2 + 1).min(ch - 1);
            for x in 0..nw {
                let x0 = (x * 2).min(cw - 1);
                let x1 = (x * 2 + 1).min(cw - 1);
                let idx = |xx: u32, yy: u32| ((yy * cw + xx) * 4) as usize;
                let (a, b, c, d) = (idx(x0, y0), idx(x1, y0), idx(x0, y1), idx(x1, y1));
                let o = ((y * nw + x) * 4) as usize;
                for k in 0..4 {
                    let s = prev[a + k] as u32 + prev[b + k] as u32 + prev[c + k] as u32 + prev[d + k] as u32;
                    next[o + k] = ((s + 2) / 4) as u8;
                }
            }
        }
        levels.push(next);
        cw = nw;
        ch = nh;
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_lengths_match_wgpu_expectations() {
        for (w, h) in [(1u32, 1u32), (2, 2), (5, 3), (64, 32), (1000, 667)] {
            let m = build_mips(vec![0; (w * h * 4) as usize], w, h);
            let expected = 32 - w.max(h).leading_zeros();
            assert_eq!(m.len() as u32, expected, "{w}x{h}");
            let (mut cw, mut ch) = (w, h);
            for level in &m {
                assert_eq!(level.len(), (cw * ch * 4) as usize);
                cw = (cw / 2).max(1);
                ch = (ch / 2).max(1);
            }
        }
    }

    #[test]
    fn averaging() {
        let base = vec![0, 0, 0, 255, 100, 100, 100, 255, 100, 100, 100, 255, 200, 200, 200, 255];
        let m = build_mips(base, 2, 2);
        assert_eq!(m[1], vec![100, 100, 100, 255]);
    }

    #[test]
    fn box_resize_averages_and_preserves_flat_colour() {
        let flat = vec![10u8, 20, 30, 255].repeat(7 * 5);
        let out = box_resize(&flat, 7, 5, 3, 2);
        assert!(out.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
        let base = vec![0, 0, 0, 255, 100, 100, 100, 255, 100, 100, 100, 255, 200, 200, 200, 255];
        assert_eq!(box_resize(&base, 2, 2, 1, 1), vec![100, 100, 100, 255]);
    }

    #[test]
    fn premultiply_works() {
        let mut p = vec![200, 100, 50, 128, 10, 20, 30, 255];
        premultiply(&mut p);
        assert_eq!(p, vec![100, 50, 25, 128, 10, 20, 30, 255]);
    }
}
