//! Glyph masks use the user's installed system fonts, in physical pixels.
use crate::{
    design::{Color, Rect},
    graphics::Context,
};
use ab_glyph::{Font, FontArc, ScaleFont, point};
use raqote::Point;
use std::{path::PathBuf, sync::LazyLock};

#[derive(Clone, Copy)]
pub enum Weight {
    Normal,
    Medium,
    Bold,
}
pub enum Alignment {
    Left,
    Center,
}

fn load(names: &[&str]) -> Option<FontArc> {
    let dir = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    names
        .iter()
        .find_map(|name| FontArc::try_from_vec(std::fs::read(dir.join(name)).ok()?).ok())
}
fn font(weight: Weight, mono: bool) -> Option<&'static FontArc> {
    static NORMAL: LazyLock<Option<FontArc>> =
        LazyLock::new(|| load(&["segoeui.ttf", "tahoma.ttf", "arial.ttf"]));
    static BOLD: LazyLock<Option<FontArc>> =
        LazyLock::new(|| load(&["segoeuib.ttf", "tahomabd.ttf", "arialbd.ttf"]));
    static MONO: LazyLock<Option<FontArc>> = LazyLock::new(|| load(&["consola.ttf", "cour.ttf"]));
    if mono {
        MONO.as_ref()
    } else if matches!(weight, Weight::Bold) {
        BOLD.as_ref()
    } else {
        None
    }
    .or(NORMAL.as_ref())
}
fn em(font: &FontArc, size: f64) -> f32 {
    size as f32 * font.height_unscaled() / font.units_per_em().unwrap_or(1000.)
}
pub fn width(_c: &Context, text: &str, size: f64, w: Weight, mono: bool) -> f64 {
    let Some(font) = font(w, mono) else { return 0. };
    let f = font.as_scaled(em(font, size));
    text.chars()
        .map(|ch| f.h_advance(f.glyph_id(ch)) as f64)
        .sum()
}
pub fn draw(
    c: &Context,
    text: &str,
    (size, w, rgb, mono): (f64, Weight, Color, bool),
    rect: Rect,
    align: Alignment,
) {
    if text.is_empty() {
        return;
    }
    let Some(font) = font(w, mono) else {
        return;
    };
    let transform = c.transform();
    let dpi = transform.m11.hypot(transform.m12);
    let scale = em(font, size) * dpi;
    let f = font.as_scaled(scale);
    let limit = rect.2 as f32 * dpi;
    let mut ids = Vec::new();
    let mut len = 0.;
    for ch in text.chars() {
        let id = f.glyph_id(ch);
        let width = f.h_advance(id);
        if len + width > limit + 0.5 {
            let dots = f.glyph_id('…');
            let dw = f.h_advance(dots);
            while len + dw > limit
                && let Some(last) = ids.pop()
            {
                len -= f.h_advance(last);
            }
            ids.push(dots);
            len += dw;
            break;
        }
        ids.push(id);
        len += width;
    }
    let origin = transform.transform_point(Point::new(rect.0 as f32, rect.center().1 as f32));
    let mut x = origin.x
        + if matches!(align, Alignment::Center) {
            (limit - len) * 0.5
        } else {
            0.
        };
    let baseline = (origin.y + (f.ascent() + f.descent()) * 0.5).round();
    let mut target = c.target.borrow_mut();
    let (width, height) = (target.width(), target.height());
    let pixels = target.get_data_mut();
    for id in ids {
        let glyph = id.with_scale_and_position(scale, point(x, baseline));
        x += f.h_advance(id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            // The glyph origin is already in device space. Composite coverage
            // directly into the opaque window, without a second transform.
            outline.draw(|dx, dy, coverage| {
                let x = bounds.min.x as i32 + dx as i32;
                let y = bounds.min.y as i32 + dy as i32;
                if x < 0 || y < 0 || x >= width || y >= height {
                    return;
                }
                let pixel = &mut pixels[(y * width + x) as usize];
                let alpha = (coverage.clamp(0., 1.) * 255.).round() as u32;
                let channel = |shift: u32| {
                    let src = (rgb >> shift) & 255;
                    let dest = (*pixel >> shift) & 255;
                    (src * alpha + dest * (255 - alpha) + 127) / 255
                };
                *pixel = 0xff000000 | channel(16) << 16 | channel(8) << 8 | channel(0);
            });
        }
    }
}
