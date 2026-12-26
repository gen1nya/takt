//! The empty window and the fallback sleeve share the same landscape.
//! It is rasterized once, never on a playback frame.
use crate::graphics::ImageSurface;
use std::f32::consts::TAU;

type Color = [f32; 3];

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn sky(d: f32, y: f32) -> Color {
    let halo = (1. - d * 1.48).max(0.);
    let sky = mix([20., 19., 38.], [107., 73., 146.], halo * 1.6 + y * 0.1);
    let sky = mix(sky, [255., 115., 105.], halo * halo * 1.68);
    let sky = mix(sky, [255., 197., 123.], (halo - 0.55) * 3.2);
    let ring = (1. - (d - 0.284).abs() * 550.).max(0.);
    let sky = mix(sky, [255., 219., 194.], ring * 0.42);
    let sun = mix([255., 248., 206.], [255., 153., 83.], (y - 0.19) * 2.85);
    mix(sky, sun, (0.193 - d) * 650.)
}

// Parallel ridges slowly change phase, like traces on a storage oscilloscope.
fn ridges(x: f32, phase: f32) -> [f32; 6] {
    std::array::from_fn(|i| {
        let t = i as f32;
        let a = x * (8. + t * 0.55) + t * 1.76 + phase;
        0.47 + t * 0.084
            + a.sin() * 0.068
            + (a * 1.95 + t).sin() * 0.025
            + (a * 3.8).cos() * 0.009
            + (a * 6.7).sin() * 0.003
    })
}

const HILLS: [Color; 6] = [
    [215., 86., 96.],
    [158., 61., 102.],
    [109., 49., 106.],
    [64., 43., 90.],
    [40., 33., 71.],
    [22., 22., 45.],
];

fn landscape(width: i32, height: i32, center: f32, seed: u32) -> ImageSurface {
    let stride = width as usize * 4;
    let mut pixels = vec![0u8; stride * height as usize];
    let mut noise = seed | 1;
    let mut random = || {
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        noise as f32 / u32::MAX as f32
    };
    let phase = (seed % 1000) as f32 / 1000. * TAU;
    for col in 0..width {
        let x = (col as f32 - width as f32 * center) / height as f32;
        let levels = ridges(x, phase);
        let fade = if center > 0.6 { (-x - 0.12) * 1.62 } else { 0. };
        for row in 0..height {
            let y = row as f32 / height as f32;
            let d = (x * x + (y - 0.38).powi(2)).sqrt();
            let mut color = sky(d, y);
            if random() > 0.9991 && d > 0.23 {
                color = mix(color, [255.; 3], random() * 0.85);
            }
            for (i, ridge) in levels.iter().enumerate() {
                let depth = y - ridge;
                if depth < 0. {
                    continue;
                }
                let base = mix(HILLS[i], [14., 14., 29.], depth * 4.);
                let lines = ((depth * 37. + 0.5).fract() - 0.5).abs();
                let ink = (1. - lines * 7.).max(0.) * 0.28 + (1. - depth * 520.).max(0.) * 0.75;
                let edge = mix([255., 171., 115.], [170., 137., 255.], i as f32 / 5.);
                color = mix(base, edge, ink * (1. - depth * 3.8).max(0.));
            }
            color = mix(color, [21., 20., 30.], fade);
            let grain = (random() + random() - 1.) * (18. - 13. * fade.min(1.));
            let [r, g, b] = color.map(|v| (v + grain) as u8);
            let offset = row as usize * stride + col as usize * 4;
            pixels[offset..offset + 4]
                .copy_from_slice(&u32::from_be_bytes([255, r, g, b]).to_ne_bytes());
        }
    }
    #[cfg(not(windows))]
    return ImageSurface::create_for_data(
        pixels,
        gtk::cairo::Format::Rgb24,
        width,
        height,
        stride as i32,
    )
    .unwrap();
    #[cfg(windows)]
    ImageSurface::from_bgra(width, height, &pixels)
}

pub fn poster(width: i32, height: i32) -> ImageSurface {
    landscape(width * 2, height * 2, 0.747, 0)
}

pub fn sleeve(name: &str) -> ImageSurface {
    let seed = name
        .bytes()
        .fold(0u32, |n, b| n.wrapping_mul(31).wrapping_add(b.into()));
    landscape(480, 480, 0.5, seed)
}
