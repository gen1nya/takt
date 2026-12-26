//! Takt's drawing primitives. All dimensions are logical pixels.
use crate::graphics::{Context, Error, ImageSurface, LineCap, LineJoin, LinearGradient};
#[cfg(windows)]
use crate::win::text as pango;
#[cfg(not(windows))]
use gtk::pango;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub type Painted = Result<(), Error>;
pub type Color = u32;
pub const PAPER: Color = 0xfff8f2;
pub const INK: Color = 0x22181c;
pub const ACCENT: Color = 0xffa77e;
pub const SECONDARY: Color = 0xb9b4c3;
pub const MUTED: Color = 0x968fa4;
pub const BG: Color = 0x17161f;
pub const LILAC: Color = 0xbea2ff;

#[derive(Clone, Copy)]
pub struct Rect(pub f64, pub f64, pub f64, pub f64);

impl Rect {
    pub fn center(self) -> (f64, f64) {
        (self.0 + self.2 / 2., self.1 + self.3 / 2.)
    }

    pub fn contains(self, x: f64, y: f64) -> bool {
        (self.0..=self.0 + self.2).contains(&x) && (self.1..=self.1 + self.3).contains(&y)
    }

    pub fn fraction(self, x: f64) -> f64 {
        ((x - self.0) / self.2).clamp(0., 1.)
    }

    pub fn inset(self, d: f64) -> Self {
        Self(self.0 + d, self.1 + d, self.2 - 2. * d, self.3 - 2. * d)
    }

    pub fn path(self, c: &Context, radius: f64) {
        let Self(x, y, w, h) = self;
        let r = radius.min(h * 0.5).min(w * 0.5);
        c.new_sub_path();
        c.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.);
        c.arc(x + w - r, y + h - r, r, 0., FRAC_PI_2);
        c.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
        c.arc(x + r, y + r, r, PI, 3. * FRAC_PI_2);
        c.close_path();
    }

    pub fn fill(self, c: &Context, radius: f64, color: Color, alpha: f64) -> Painted {
        self.path(c, radius);
        ink(c, color, alpha);
        c.fill()
    }

    pub fn stroke(self, c: &Context, radius: f64, color: Color, alpha: f64) -> Painted {
        self.path(c, radius);
        c.set_line_width(1.);
        ink(c, color, alpha);
        c.stroke()
    }

    pub fn image(self, c: &Context, radius: f64, image: &ImageSurface) -> Painted {
        c.save()?;
        self.path(c, radius);
        c.clip();
        let (x, y) = self.center();
        c.translate(x, y);
        let (w, h) = (image.width() as f64, image.height() as f64);
        let scale = (self.2 / w).max(self.3 / h);
        c.scale(scale, scale);
        #[cfg(not(windows))]
        {
            c.set_source_surface(image, -w / 2., -h / 2.)?;
            c.paint()?;
        }
        #[cfg(windows)]
        c.draw_image(image, -w / 2., -h / 2.);
        c.restore()
    }
}

pub fn ink(c: &Context, color: Color, alpha: f64) {
    let component = |n: u32| ((color >> n) & 255) as f64 / 255.;
    c.set_source_rgba(component(16), component(8), component(0), alpha);
}

pub fn sunset(x: f64, w: f64) -> LinearGradient {
    let g = LinearGradient::new(x, 0., x + w, 0.);
    g.add_color_stop_rgb(0., 1., 0.72, 0.46);
    g.add_color_stop_rgb(0.44, 1., 0.52, 0.53);
    g.add_color_stop_rgb(0.72, 0.87, 0.52, 0.77);
    g.add_color_stop_rgb(1., 0.66, 0.61, 1.);
    g
}

#[derive(Clone, Copy)]
pub struct Text(f64, pango::Weight, Color, bool);
pub const HERO: Text = Text(32., pango::Weight::Bold, PAPER, false);
pub const BRAND: Text = Text(18., pango::Weight::Bold, PAPER, false);
pub const TITLE: Text = Text(27., pango::Weight::Bold, PAPER, false);
pub const MINI_TITLE: Text = Text(17., pango::Weight::Bold, PAPER, false);
pub const MINI_TIME: Text = Text(11., pango::Weight::Medium, SECONDARY, true);
pub const BODY: Text = Text(16., pango::Weight::Medium, SECONDARY, false);
pub const BUTTON: Text = Text(15., pango::Weight::Bold, INK, false);
pub const SMALL: Text = Text(13., pango::Weight::Medium, SECONDARY, false);
pub const TAG: Text = Text(11., pango::Weight::Bold, ACCENT, false);
pub const SCALE: Text = Text(10., pango::Weight::Normal, MUTED, true);
pub const TIME: Text = Text(13., pango::Weight::Medium, SECONDARY, true);
const TEN: Text = Text(10., pango::Weight::Bold, PAPER, false);

impl Text {
    pub fn color(mut self, color: Color) -> Self {
        self.2 = color;
        self
    }

    #[cfg(not(windows))]
    fn layout(self, c: &Context, text: &str, width: f64) -> pango::Layout {
        let layout = pangocairo::functions::create_layout(c);
        let mut font = pango::FontDescription::new();
        font.set_family(if self.3 {
            "Adwaita Mono, monospace"
        } else {
            "Adwaita Sans, Noto Sans, sans-serif"
        });
        font.set_absolute_size(self.0 * pango::SCALE as f64);
        font.set_weight(self.1);
        layout.set_font_description(Some(&font));
        layout.set_single_paragraph_mode(true);
        layout.set_width((width * pango::SCALE as f64) as i32);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_text(text);
        layout
    }

    #[cfg(not(windows))]
    pub fn width(self, c: &Context, text: &str) -> f64 {
        self.layout(c, text, 640.).pixel_size().0 as f64
    }

    pub fn draw(self, c: &Context, text: &str, x: f64, y: f64, width: f64) {
        self.draw_at(c, text, Rect(x, y, width, 0.), pango::Alignment::Left);
    }

    pub fn center(self, c: &Context, text: &str, rect: Rect) {
        self.draw_at(c, text, rect, pango::Alignment::Center);
    }

    #[cfg(windows)]
    pub fn width(self, c: &Context, text: &str) -> f64 {
        pango::width(c, text, self.0, self.1, self.3)
    }
    #[cfg(windows)]
    fn draw_at(self, c: &Context, text: &str, rect: Rect, align: pango::Alignment) {
        pango::draw(c, text, (self.0, self.1, self.2, self.3), rect, align);
    }
    #[cfg(not(windows))]
    fn draw_at(self, c: &Context, text: &str, rect: Rect, align: pango::Alignment) {
        let layout = self.layout(c, text, rect.2);
        layout.set_alignment(align);
        layout.set_auto_dir(false);
        let height = layout.pixel_size().1 as f64;
        c.move_to(rect.0, (rect.center().1 - height / 2.).round());
        ink(c, self.2, 1.);
        pangocairo::functions::show_layout(c, &layout);
    }
}

pub enum Icon {
    Mark,
    Open,
    Resize { expand: bool },
    Minimize,
    Close,
    Play,
    Pause,
    Queue,
    Previous,
    Next,
    Back,
    Forward,
    Repeat,
    Volume(f64),
}

impl Icon {
    // All icons use a shared 24-unit grid centered at the origin.
    pub fn draw(self, c: &Context, center: (f64, f64), size: f64, color: Color) -> Painted {
        c.save()?;
        c.translate(center.0, center.1);
        c.scale(size / 24., size / 24.);
        c.set_line_width(1.8);
        c.set_line_cap(LineCap::Round);
        c.set_line_join(LineJoin::Round);
        ink(c, color, 1.);
        match self {
            Self::Resize { expand } => {
                for _ in 0..2 {
                    c.move_to(2., -2.);
                    c.line_to(8., -8.);
                    if expand {
                        c.move_to(2., -8.);
                        c.line_to(8., -8.);
                        c.line_to(8., -2.);
                    } else {
                        c.move_to(2., -8.);
                        c.line_to(2., -2.);
                        c.line_to(8., -2.);
                    }
                    c.stroke()?;
                    c.rotate(PI);
                }
            }
            Self::Mark => {
                for (i, h) in [7., 15., 23., 13., 8.].iter().enumerate() {
                    Rect(i as f64 * 5. - 11.6, -h / 2., 3.2, *h).path(c, 2.);
                }
                c.set_source(sunset(-12., 24.))?;
                c.fill()?;
            }
            Self::Open => {
                c.move_to(-10., 5.);
                c.line_to(-10., -6.);
                c.curve_to(-10., -7.5, -9., -8., -8., -8.);
                c.line_to(-3., -8.);
                c.line_to(0., -5.);
                c.line_to(6., -5.);
                c.curve_to(8., -5., 8., -4., 8., -2.);
                c.move_to(-10., 6.);
                c.line_to(-7.3, -1.);
                c.curve_to(-7., -2., -6.5, -2., -5., -2.);
                c.line_to(9., -2.);
                c.curve_to(10., -2., 11., -1.6, 10.5, 0.);
                c.line_to(8., 7.);
                c.curve_to(7.7, 7.8, 7.2, 8., 6., 8.);
                c.line_to(-8., 8.);
                c.curve_to(-9.5, 8., -10., 7., -10., 5.);
            }
            Self::Minimize => {
                c.move_to(-7., 1.);
                c.line_to(7., 1.);
            }
            Self::Close => {
                c.move_to(-6., -6.);
                c.line_to(6., 6.);
                c.move_to(-6., 6.);
                c.line_to(6., -6.);
            }
            Self::Play => {
                c.move_to(-6.5, -8.);
                c.curve_to(-6.5, -10., -5., -10.6, -3.3, -9.6);
                c.line_to(9., -1.9);
                c.curve_to(10.6, -0.9, 10.6, 0.9, 9., 1.9);
                c.line_to(-3.3, 9.6);
                c.curve_to(-5., 10.6, -6.5, 10., -6.5, 8.);
                c.close_path();
                c.fill()?;
            }
            Self::Pause => {
                Rect(-7.5, -9., 5.4, 18.).path(c, 1.8);
                Rect(2.1, -9., 5.4, 18.).path(c, 1.8);
                c.fill()?;
            }
            Self::Queue => {
                for (y, right) in [(-6., 9.), (0., 2.), (6., 2.)] {
                    c.move_to(-9., y);
                    c.line_to(right, y);
                }
                c.stroke()?;
                c.move_to(6., -0.5);
                c.line_to(11., 3.);
                c.line_to(6., 6.5);
                c.close_path();
                c.fill()?;
            }
            Self::Previous | Self::Next => {
                if matches!(self, Self::Previous) {
                    c.scale(-1., 1.);
                }
                c.move_to(-7., -7.);
                c.curve_to(-7., -8.7, -6., -9., -4.5, -8.);
                c.line_to(5., -1.6);
                c.curve_to(6.6, -0.5, 6.6, 0.5, 5., 1.6);
                c.line_to(-4.5, 8.);
                c.curve_to(-6., 9., -7., 8.7, -7., 7.);
                c.close_path();
                Rect(6.5, -8.5, 2.5, 17.).path(c, 1.25);
                c.fill()?;
            }
            Self::Back | Self::Forward => {
                TEN.color(color).center(c, "10", Rect(-8., -6.5, 16., 15.));
                c.save()?;
                if matches!(self, Self::Back) {
                    c.scale(-1., 1.);
                }
                c.set_line_width(1.6);
                c.arc(0., 1., 9.2, -0.7, 5.0);
                c.move_to(-0.2, -11.);
                c.line_to(3., -8.);
                c.line_to(-0.2, -5.3);
                c.stroke()?;
                c.restore()?;
            }
            Self::Repeat => {
                for _ in 0..2 {
                    c.move_to(-9., 1.);
                    c.line_to(-9., -2.);
                    c.curve_to(-9., -5., -7., -6., -5., -6.);
                    c.line_to(8., -6.);
                    c.move_to(5., -9.);
                    c.line_to(8., -6.);
                    c.line_to(5., -3.);
                    c.stroke()?;
                    c.rotate(PI);
                }
            }
            Self::Volume(level) => {
                c.move_to(-10., -3.5);
                c.line_to(-6., -3.5);
                c.line_to(-1., -8.);
                c.line_to(-1., 8.);
                c.line_to(-6., 3.5);
                c.line_to(-10., 3.5);
                c.close_path();
                if level == 0. {
                    c.move_to(4., -3.);
                    c.line_to(10., 3.);
                    c.move_to(4., 3.);
                    c.line_to(10., -3.);
                } else {
                    c.new_sub_path();
                    c.arc(0., 0., 5., -0.8, 0.8);
                    if level > 0.42 {
                        c.new_sub_path();
                        c.arc(0., 0., 9.5, -0.8, 0.8);
                    }
                }
            }
        }
        c.stroke()?;
        c.restore()
    }
}

pub fn slider(c: &Context, rect: Rect, value: f64, hot: bool, primary: bool) -> Painted {
    let (x, y) = (rect.0, rect.center().1);
    let h = if hot { 6. } else { 4. };
    let track = Rect(x, y - h / 2., rect.2, h);
    track.fill(c, h / 2., PAPER, 0.16)?;
    let w = value.clamp(0., 1.) * rect.2;
    if w > 0. {
        Rect(x, track.1, w, h).fill(c, h / 2., if primary { ACCENT } else { SECONDARY }, 1.)?;
    }
    if primary || hot {
        ink(c, if hot { PAPER } else { ACCENT }, 1.);
        c.arc(x + w, y, if hot { 7. } else { 5.5 }, 0., TAU);
        c.fill()?;
    }
    Ok(())
}
