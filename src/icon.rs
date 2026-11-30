//! A small procedurally drawn app icon (purple-blue rounded square with a play triangle),
//! so the project needs no binary image files.

pub fn rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let radius = s * 0.22;
    let tri = [(0.38 * s, 0.27 * s), (0.38 * s, 0.73 * s), (0.76 * s, 0.5 * s)];
    let mut out = Vec::with_capacity((size * size * 4) as usize);

    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            if !inside_rounded_square(px, py, s, radius) {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            if inside_triangle((px, py), tri) {
                out.extend_from_slice(&[255, 255, 255, 255]);
                continue;
            }
            let t = (px + py) / (2.0 * s);
            let lerp = |a: f32, b: f32| (a + (b - a) * t) as u8;
            out.extend_from_slice(&[lerp(124.0, 37.0), lerp(58.0, 99.0), lerp(237.0, 235.0), 255]);
        }
    }
    out
}

fn inside_rounded_square(x: f32, y: f32, s: f32, r: f32) -> bool {
    let cx = x.clamp(r, s - r);
    let cy = y.clamp(r, s - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

fn inside_triangle(p: (f32, f32), t: [(f32, f32); 3]) -> bool {
    let sign = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        (a.0 - c.0) * (b.1 - c.1) - (b.0 - c.0) * (a.1 - c.1)
    };
    let d1 = sign(p, t[0], t[1]);
    let d2 = sign(p, t[1], t[2]);
    let d3 = sign(p, t[2], t[0]);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_right_size_and_transparent_corner_and_white_center() {
        let n = 64;
        let px = rgba(n);
        assert_eq!(px.len(), (n * n * 4) as usize);
        assert_eq!(px[3], 0, "top-left corner is transparent");
        let center = ((n / 2 * n + n / 2) * 4) as usize;
        assert_eq!(&px[center..center + 4], &[255, 255, 255, 255]);
    }
}
