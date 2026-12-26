//! Software rasterizer for the same paths and gradients as the GTK view.
//! The buffer is native premultiplied BGRA, also accepted by softbuffer.
use raqote::{
    Color, DrawOptions, DrawTarget, Gradient, GradientStop, Image, PathBuilder, Point, SolidSource,
    Source, Spread, StrokeStyle, Transform, Vector,
};
pub use raqote::{LineCap, LineJoin};
use std::cell::{Cell, RefCell};

pub type Error = std::convert::Infallible;
type Painted = Result<(), Error>;

pub struct ImageSurface {
    w: i32,
    h: i32,
    pixels: Vec<u32>,
}
impl ImageSurface {
    pub fn from_bgra(w: i32, h: i32, data: &[u8]) -> Self {
        Self {
            w,
            h,
            pixels: data
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes)
                .collect(),
        }
    }
    pub fn from_rgba(image: &image::RgbaImage) -> Self {
        let pixels = image
            .pixels()
            .map(|p| {
                let [r, g, b, a] = p.0;
                let pre = |v: u8| (v as u32 * a as u32 / 255) as u8;
                u32::from_be_bytes([a, pre(r), pre(g), pre(b)])
            })
            .collect();
        Self {
            w: image.width() as i32,
            h: image.height() as i32,
            pixels,
        }
    }
    pub fn width(&self) -> i32 {
        self.w
    }
    pub fn height(&self) -> i32 {
        self.h
    }
}

fn byte(v: f64) -> u8 {
    (v * 255.).round() as u8
}
pub struct LinearGradient {
    stops: RefCell<Vec<GradientStop>>,
    a: Point,
    b: Point,
    radial: Option<f32>,
}
impl LinearGradient {
    pub fn new(x: f64, y: f64, x2: f64, y2: f64) -> Self {
        Self {
            stops: RefCell::default(),
            a: Point::new(x as f32, y as f32),
            b: Point::new(x2 as f32, y2 as f32),
            radial: None,
        }
    }
    pub fn add_color_stop_rgb(&self, t: f64, r: f64, g: f64, b: f64) {
        self.add_color_stop_rgba(t, r, g, b, 1.);
    }
    pub fn add_color_stop_rgba(&self, t: f64, r: f64, g: f64, b: f64, a: f64) {
        self.stops.borrow_mut().push(GradientStop {
            position: t as f32,
            color: Color::new(byte(a), byte(r), byte(g), byte(b)),
        });
    }
}
pub struct RadialGradient(LinearGradient);
impl RadialGradient {
    pub fn new(x: f64, y: f64, _r: f64, x2: f64, y2: f64, r2: f64) -> Self {
        let mut g = LinearGradient::new(x, y, x2, y2);
        g.radial = Some(r2 as f32);
        Self(g)
    }
}
impl std::ops::Deref for RadialGradient {
    type Target = LinearGradient;
    fn deref(&self) -> &LinearGradient {
        &self.0
    }
}

#[derive(Clone)]
struct State {
    source: Source<'static>,
    style: StrokeStyle,
    transform: Transform,
    clips: usize,
}
pub struct Context {
    pub target: RefCell<DrawTarget>,
    path: RefCell<PathBuilder>,
    new_path: Cell<bool>,
    state: RefCell<State>,
    stack: RefCell<Vec<State>>,
}

impl Context {
    pub fn new(width: i32, height: i32, dpi: f32) -> Self {
        let mut target = DrawTarget::new(width, height);
        let transform = Transform::scale(dpi, dpi);
        target.set_transform(&transform);
        Self {
            target: RefCell::new(target),
            path: RefCell::new(PathBuilder::new()),
            new_path: Cell::new(true),
            stack: RefCell::default(),
            state: RefCell::new(State {
                source: Source::Solid(SolidSource::from_unpremultiplied_argb(255, 0, 0, 0)),
                style: StrokeStyle::default(),
                transform,
                clips: 0,
            }),
        }
    }
    pub fn save(&self) -> Painted {
        self.stack.borrow_mut().push(self.state.borrow().clone());
        Ok(())
    }
    pub fn restore(&self) -> Painted {
        let prev = self.stack.borrow_mut().pop().unwrap();
        let mut target = self.target.borrow_mut();
        for _ in prev.clips..self.state.borrow().clips {
            target.pop_clip();
        }
        target.set_transform(&prev.transform);
        self.state.replace(prev);
        Ok(())
    }
    pub fn transform(&self) -> Transform {
        self.state.borrow().transform
    }
    fn update(&self, t: Transform) {
        self.state.borrow_mut().transform = t;
        self.target.borrow_mut().set_transform(&t);
    }
    pub fn translate(&self, x: f64, y: f64) {
        self.update(
            self.transform()
                .pre_translate(Vector::new(x as f32, y as f32)),
        )
    }
    pub fn scale(&self, x: f64, y: f64) {
        self.update(self.transform().pre_scale(x as f32, y as f32))
    }
    pub fn rotate(&self, a: f64) {
        let (s, c) = (a as f32).sin_cos();
        self.update(Transform::new(c, s, -s, c, 0., 0.).then(&self.transform()))
    }
    pub fn set_line_width(&self, v: f64) {
        self.state.borrow_mut().style.width = v as f32;
    }
    pub fn set_line_cap(&self, v: LineCap) {
        self.state.borrow_mut().style.cap = v;
    }
    pub fn set_line_join(&self, v: LineJoin) {
        self.state.borrow_mut().style.join = v;
    }
    pub fn set_source_rgba(&self, r: f64, g: f64, b: f64, a: f64) {
        self.state.borrow_mut().source = Source::Solid(SolidSource::from_unpremultiplied_argb(
            byte(a),
            byte(r),
            byte(g),
            byte(b),
        ));
    }
    pub fn set_source(&self, g: impl AsRef<LinearGradient>) -> Painted {
        let g = g.as_ref();
        let stops = Gradient {
            stops: g.stops.borrow().clone(),
        };
        self.state.borrow_mut().source = match g.radial {
            Some(r) => Source::new_radial_gradient(stops, g.a, r, Spread::Pad),
            None => Source::new_linear_gradient(stops, g.a, g.b, Spread::Pad),
        };
        Ok(())
    }
    pub fn new_sub_path(&self) {
        self.new_path.set(true);
    }
    pub fn move_to(&self, x: f64, y: f64) {
        self.path.borrow_mut().move_to(x as f32, y as f32);
        self.new_path.set(false);
    }
    pub fn line_to(&self, x: f64, y: f64) {
        self.path.borrow_mut().line_to(x as f32, y as f32);
    }
    pub fn curve_to(&self, x: f64, y: f64, u: f64, v: f64, a: f64, b: f64) {
        self.path
            .borrow_mut()
            .cubic_to(x as f32, y as f32, u as f32, v as f32, a as f32, b as f32);
    }
    pub fn arc(&self, x: f64, y: f64, r: f64, a: f64, b: f64) {
        if self.new_path.get() {
            self.move_to(x + r * a.cos(), y + r * a.sin());
        }
        self.path
            .borrow_mut()
            .arc(x as f32, y as f32, r as f32, a as f32, (b - a) as f32);
    }
    pub fn close_path(&self) {
        self.path.borrow_mut().close();
        self.new_sub_path();
    }
    fn take_path(&self) -> raqote::Path {
        self.new_sub_path();
        self.path.replace(PathBuilder::new()).finish()
    }
    pub fn clip(&self) {
        self.target.borrow_mut().push_clip(&self.take_path());
        self.state.borrow_mut().clips += 1;
    }
    pub fn draw_image(&self, img: &ImageSurface, x: f64, y: f64) {
        let image = Image {
            width: img.w,
            height: img.h,
            data: &img.pixels,
        };
        self.target
            .borrow_mut()
            .draw_image_at(x as f32, y as f32, &image, &DrawOptions::default());
    }
    pub fn paint(&self) -> Painted {
        let mut target = self.target.borrow_mut();
        let (w, h) = (target.width(), target.height());
        target.fill_rect(
            0.,
            0.,
            w as f32,
            h as f32,
            &self.state.borrow().source,
            &DrawOptions::default(),
        );
        Ok(())
    }
    pub fn fill(&self) -> Painted {
        self.target.borrow_mut().fill(
            &self.take_path(),
            &self.state.borrow().source,
            &DrawOptions::default(),
        );
        Ok(())
    }
    pub fn stroke(&self) -> Painted {
        let state = self.state.borrow();
        self.target.borrow_mut().stroke(
            &self.take_path(),
            &state.source,
            &state.style,
            &DrawOptions::default(),
        );
        Ok(())
    }
}
impl AsRef<LinearGradient> for LinearGradient {
    fn as_ref(&self) -> &LinearGradient {
        self
    }
}
impl AsRef<LinearGradient> for RadialGradient {
    fn as_ref(&self) -> &LinearGradient {
        &self.0
    }
}
