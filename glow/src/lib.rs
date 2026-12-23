//! The soft light behind the glass panels. Computed anew for each frame, so it needs
//! no stored picture. Because it is already smooth, panels over it look frosted without a blur.

/// x, y, radius (relative to the window), colour, strength.
type Spot = (f32, f32, f32, [f32; 3], f32);

const LIGHT: ([f32; 3], [Spot; 4]) = ([246.0, 243.0, 236.0], [
    (0.00, 0.00, 0.46, [240.0, 205.0, 184.0], 0.62),
    (0.04, 1.00, 0.44, [230.0, 219.0, 198.0], 0.70),
    (1.00, 0.00, 0.50, [251.0, 236.0, 220.0], 0.80),
    (0.72, 1.06, 0.52, [240.0, 214.0, 196.0], 0.58),
]);
const DARK: ([f32; 3], [Spot; 4]) = ([33.0, 32.0, 30.0], [
    (0.00, 0.00, 0.46, [88.0, 56.0, 44.0], 0.62),
    (0.04, 1.00, 0.44, [50.0, 45.0, 39.0], 0.70),
    (1.00, 0.00, 0.50, [46.0, 41.0, 37.0], 0.70),
    (0.72, 1.06, 0.52, [74.0, 50.0, 41.0], 0.55),
]);
const STEP: usize = 16;

/// Only inside `area`: left, top, right and bottom. Every pixel is the same however it is divided.
pub fn fill(buf: &mut [u32], width: usize, height: usize, dark: bool, area: [usize; 4]) {
    let (base, spots) = if dark { &DARK } else { &LIGHT };
    let aspect = height as f32 / width as f32;
    // Red, green and blue in one number with 13 bits behind the point each, so one addition moves all three.
    let pack = |c: [i32; 3]| ((c[0] as i64) << 42) + ((c[1] as i64) << 21) + c[2] as i64;
    let color = |x: usize, y: usize| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let mut c = *base;
        for (sx, sy, r, rgb, k) in spots {
            let (dx, dy) = (u - sx, (v - sy) * aspect.max(0.7));
            let t = (1.0 - (dx * dx + dy * dy) / (r * r)).max(0.0);
            let a = t * t * k;
            for i in 0..3 {
                c[i] += (rgb[i] - c[i]) * a;
            }
        }
        c.map(|v| (v * 8192.0) as i32)
    };
    // Exact colour every 16 pixels both ways, straight lines between, and a small dither against banding.
    const DITHER: [[i32; 2]; 2] = [[1024, 5120], [7168, 3072]];
    let step = STEP as i32;
    let [left, top, right, bottom] = area;
    let first = left / STEP;
    let line = |y: usize| -> Vec<[i32; 3]> { (first..=right.div_ceil(STEP)).map(|i| color(i * STEP, y)).collect() };
    let mut band = usize::MAX;
    let (mut over, mut under) = (vec![], vec![]);
    for (y, row) in buf.chunks_exact_mut(width).enumerate().take(bottom).skip(top) {
        if y / STEP != band {
            band = y / STEP;
            (over, under) = (line(band * STEP), line((band + 1) * STEP));
        }
        let at = |i: usize| [0, 1, 2].map(|k| over[i][k] + (under[i][k] - over[i][k]) / step * (y % STEP) as i32);
        let dither = DITHER[y & 1].map(|n| pack([n; 3]));
        let mut a = at(0);
        for (i, part) in row[..right].chunks_mut(STEP).enumerate().skip(first) {
            let b = at(i + 1 - first);
            let d = pack([0, 1, 2].map(|k| (b[k] - a[k]) / step));
            let from = left.saturating_sub(i * STEP);
            // Two pixels side by side, one for each half of the dither, both moving two steps.
            let from_c = pack(a) + d * from as i64;
            let (mut c0, mut c1) = (from_c + dither[from & 1], from_c + d + dither[(from + 1) & 1]);
            let px = |v: i64| 0xFF00_0000 | (v >> 39) as u32 & 0xFF_0000 | (v >> 26) as u32 & 0xFF00 | (v >> 13) as u32 & 0xFF;
            let mut pairs = part[from..].chunks_exact_mut(2);
            for p in &mut pairs {
                p[0] = px(c0);
                p[1] = px(c1);
                c0 += 2 * d;
                c1 += 2 * d;
            }
            if let [last] = pairs.into_remainder() {
                *last = px(c0);
            }
            a = b;
        }
    }
}

#[cfg(test)]
#[test]
fn fills_odd_sizes() {
    for (w, h) in [(1, 1), (17, 3), (1040, 720)] {
        for dark in [false, true] {
            let mut b = vec![0; w * h];
            fill(&mut b, w, h, dark, [0, 0, w, h]);
            assert!(b.iter().all(|p| p >> 24 == 255));
            // In parts it is the same, and nothing outside is touched.
            let mut c = b.clone();
            let area = [w / 3, h / 4, w - w / 5, h - h / 6];
            for (i, p) in c.iter_mut().enumerate() {
                if (area[0]..area[2]).contains(&(i % w)) && (area[1]..area[3]).contains(&(i / w)) {
                    *p = 0;
                }
            }
            fill(&mut c, w, h, dark, area);
            assert!(b == c);
            // Light and dark differ, and neither runs over into another colour.
            assert!(b.iter().all(|p| [16, 8, 0].iter().all(|k| (p >> k & 255 > 128) != dark)));
        }
    }
}
