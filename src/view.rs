mod panel;

use crate::graphics::{Context, ImageSurface, LinearGradient, RadialGradient};
use crate::{
    art,
    design::*,
    player::{Player, Track},
    queue::Intent,
    spectrum::BARS,
};
use std::{collections::HashMap, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Full,
    Mini,
}

impl Layout {
    pub fn window(self) -> Rect {
        match self {
            Self::Full => Rect(0., 0., 640., 384.),
            Self::Mini => Rect(0., 0., 416., 166.),
        }
    }

    pub fn graph(self) -> Rect {
        match self {
            Self::Full => Rect(244., 177., 368., 57.),
            Self::Mini => Rect(102., 58., 300., 30.),
        }
    }

    #[cfg(not(windows))]
    pub fn timeline(self) -> Rect {
        match self {
            Self::Full => Rect(0., 268., 640., 34.),
            Self::Mini => Rect(0., 92., 416., 26.),
        }
    }

    fn cover(self) -> Rect {
        match self {
            Self::Full => Rect(28., 68., 190., 190.),
            Self::Mini => Rect(14., 14., 74., 74.),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    Choose,
    Folder,
    Queue,
    AddFiles,
    AddFolder,
    ContinueFolder,
    Row(usize),
    Remove(usize),
    Open,
    Resize,
    Minimize,
    Close,
    Seek,
    Repeat,
    Back,
    Toggle,
    Forward,
    Sound,
    Volume,
}

use Control::*;

impl Control {
    pub fn bounds(self, layout: Layout) -> Rect {
        let Rect(_, _, width, top) = layout.window();
        match self {
            AddFiles => return Rect(width - 343., top + 9., 77., 30.),
            AddFolder => return Rect(width - 260., top + 9., 77., 30.),
            ContinueFolder => return Rect(width - 177., top + 9., 163., 30.),
            Row(i) => return Rect(10., top + 48. + i as f64 * 34., width - 58., 34.),
            Remove(i) => return Rect(width - 46., top + 50. + i as f64 * 34., 30., 30.),
            _ => {}
        }
        if layout == Layout::Mini {
            return match self {
                Folder => Rect(184., 96., 98., 38.),
                Queue => Rect(83., 121., 50., 34.),
                Choose => Rect(18., 96., 158., 38.),
                Resize => Rect(318., 7., 30., 30.),
                Minimize => Rect(348., 7., 30., 30.),
                Close => Rect(378., 7., 30., 30.),
                Seek => Rect(70., 93., 276., 24.),
                Open => Rect(9., 121., 34., 34.),
                Repeat => Rect(46., 121., 34., 34.),
                Back => Rect(138., 119., 38., 38.),
                Toggle => Rect(188., 118., 40., 40.),
                Forward => Rect(240., 119., 38., 38.),
                Sound => Rect(293., 121., 34., 34.),
                Volume => Rect(330., 125., 72., 26.),
                _ => unreachable!(),
            };
        }
        match self {
            Folder => Rect(278., 227., 112., 48.),
            Queue => Rect(69., 316., 64., 44.),
            Choose => Rect(38., 227., 230., 48.),
            Open => Rect(385., 12., 110., 34.),
            Resize => Rect(508., 11., 36., 36.),
            Minimize => Rect(548., 11., 36., 36.),
            Close => Rect(588., 11., 36., 36.),
            Seek => Rect(87., 270., 466., 30.),
            Repeat => Rect(18., 316., 44., 44.),
            Back => Rect(232., 314., 48., 48.),
            Toggle => Rect(291., 309., 58., 58.),
            Forward => Rect(360., 314., 48., 48.),
            Sound => Rect(467., 316., 44., 44.),
            Volume => Rect(516., 323., 96., 30.),
            _ => unreachable!(),
        }
    }

    fn controls(loaded: bool) -> &'static [Self] {
        if loaded {
            &[
                Open, Seek, Repeat, Queue, Back, Toggle, Forward, Sound, Volume, Resize, Minimize,
                Close,
            ]
        } else {
            &[Choose, Folder, Resize, Minimize, Close]
        }
    }
}
#[derive(Default)]
pub struct View {
    pub layout: Layout,
    poster: Option<ImageSurface>,
    pub hover: Option<Control>,
    pub pressed: Option<Control>,
    pub focus: Option<Control>,
    pub dragging_file: Option<Intent>,
    pub panel: bool,
    pub offset: usize,
    pub durations: HashMap<PathBuf, Option<u64>>,
    pub notice: Option<&'static str>,
    pub preview: Option<u64>,
}

fn timestamp(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

impl View {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            ..Self::default()
        }
    }

    fn mini(&self) -> bool {
        self.layout == Layout::Mini
    }

    fn hot(&self, key: Control) -> bool {
        self.hover == Some(key) || self.pressed == Some(key)
    }

    fn button(&self, c: &Context, key: Control, icon: Icon, size: f64, color: Color) -> Painted {
        let rect = key.bounds(self.layout);
        let pressed = self.pressed == Some(key);
        let hot = self.hot(key);
        let color = match key {
            Toggle | Choose => {
                let fill = if pressed {
                    0xf48f68
                } else if hot {
                    0xffc19b
                } else {
                    ACCENT
                };
                rect.inset(if pressed { 1. } else { 0. }).fill(
                    c,
                    if key == Toggle {
                        30.
                    } else if self.mini() {
                        11.
                    } else {
                        14.
                    },
                    fill,
                    1.,
                )?;
                INK
            }
            Open if !self.mini() => {
                rect.fill(
                    c,
                    11.,
                    PAPER,
                    if pressed {
                        0.18
                    } else if hot {
                        0.13
                    } else {
                        0.065
                    },
                )?;
                PAPER
            }
            _ if hot => {
                let tint = if key == Close { 0xfc675d } else { PAPER };
                rect.fill(c, rect.2 / 2., tint, if pressed { 0.19 } else { 0.09 })?;
                PAPER
            }
            _ => color,
        };
        let center = match key {
            Choose if self.mini() => {
                SMALL
                    .color(INK)
                    .draw(c, "Выбрать файл", rect.0 + 42., rect.center().1, 112.);
                (rect.0 + 24., rect.center().1)
            }
            Choose => {
                BUTTON.draw(c, "Выбрать файл", rect.0 + 47., rect.center().1, 112.);
                let shortcut = Rect(rect.0 + 166., rect.1 + 12., 50., 24.);
                shortcut.fill(c, 6., INK, 0.10)?;
                TAG.color(INK).center(c, "Ctrl+O", shortcut);
                (rect.0 + 26., rect.center().1)
            }
            Open if !self.mini() => {
                SMALL
                    .color(PAPER)
                    .draw(c, "Открыть", rect.0 + 40., rect.center().1, 65.);
                (rect.0 + 22., rect.center().1)
            }
            _ => rect.center(),
        };
        icon.draw(c, center, if pressed { size - 1. } else { size }, color)
    }

    fn header(&self, c: &Context, loaded: bool) -> Painted {
        let mini = self.mini();
        if !mini || !loaded {
            let (x, y) = if mini { (28., 22.) } else { (40., 29.) };
            Icon::Mark.draw(c, (x, y), if mini { 20. } else { 24. }, ACCENT)?;
            BRAND.draw(c, "Такт", x + 21., y, 120.);
        }
        if loaded {
            self.button(c, Open, Icon::Open, if mini { 20. } else { 18. }, PAPER)?;
        }
        self.button(c, Resize, Icon::Resize { expand: mini }, 19., SECONDARY)?;
        self.button(c, Minimize, Icon::Minimize, 19., SECONDARY)?;
        self.button(c, Close, Icon::Close, 20., SECONDARY)
    }

    fn welcome(&mut self, c: &Context, error: Option<&str>) -> Painted {
        let window = self.layout.window();
        let poster = self
            .poster
            .get_or_insert_with(|| art::poster(window.2 as i32, window.3 as i32));
        window.image(c, 0., poster)?;
        // Keep the window controls readable over the sun and its halo.
        let shade = LinearGradient::new(0., 0., 0., if self.mini() { 43. } else { 72. });
        shade.add_color_stop_rgba(0., 0.07, 0.06, 0.12, 0.56);
        shade.add_color_stop_rgba(1., 0.07, 0.06, 0.12, 0.);
        c.set_source(&shade)?;
        c.paint()?;
        let folder = Folder.bounds(self.layout);
        folder.fill(
            c,
            if self.mini() { 11. } else { 14. },
            BG,
            if self.hot(Folder) { 0.88 } else { 0.64 },
        )?;
        folder.inset(0.5).stroke(c, 11., PAPER, 0.24)?;
        SMALL.color(PAPER).center(c, "Папка", folder);
        if self.mini() {
            if let Some(reason) = error {
                SMALL.color(PAPER).draw(c, reason, 18., 68., 240.);
            } else {
                MINI_TITLE.draw(c, "Перетащите файл или папку", 18., 68., 285.);
            }
            return self.button(c, Choose, Icon::Open, 19., INK);
        }
        if let Some(reason) = error {
            HERO.draw(c, "Ошибка открытия", 38., 147., 350.);
            BODY.draw(c, reason, 39., 188., 330.);
        } else {
            HERO.draw(c, "Перетащите", 38., 138., 340.);
            HERO.draw(c, "файл или папку", 38., 177., 340.);
        }
        self.button(c, Choose, Icon::Open, 22., INK)
    }

    fn metadata(&self, c: &Context, track: &Track) -> Painted {
        let Rect(x, _, w, _) = self.layout.graph();
        if self.mini() {
            let subtitle = track.subtitle();
            MINI_TITLE.draw(
                c,
                &track.title,
                x,
                if subtitle.is_empty() { 32. } else { 23. },
                211.,
            );
            SMALL.draw(c, &subtitle, x, 45., w);
            return Ok(());
        }
        let mut start = x;
        if !track.format.is_empty() {
            let tag = Rect(x, 70., (TAG.width(c, &track.format) + 16.).min(88.), 22.);
            tag.fill(c, 6., ACCENT, 0.115)?;
            TAG.center(c, &track.format, tag);
            start += tag.2 + 11.;
        }
        SMALL.draw(c, &track.detail(), start, 81., x + w - start);
        let subtitle = track.subtitle();
        TITLE.draw(
            c,
            &track.title,
            x,
            if subtitle.is_empty() { 133. } else { 122. },
            w,
        );
        BODY.draw(c, &subtitle, x, 153., w);
        Ok(())
    }

    pub fn graph(&self, c: &Context, p: &Player) -> Painted {
        if self.dragging_file.is_some() || p.track.is_none() {
            return Ok(());
        }
        let Rect(x, y, w, h) = self.layout.graph();
        let width = if self.mini() { 3.6 } else { 4.5 };
        let step = (w - width) / (BARS - 1) as f64;
        let zero = if self.mini() { 2. } else { 3. };
        let range = h - zero - 2.;
        for (i, &bar) in p.spectrum.bars.iter().enumerate() {
            let height = zero + range * bar as f64;
            Rect(x + step * i as f64, y + h - height, width, height).path(c, 2.);
        }
        c.set_source(sunset(x, w))?;
        c.fill()?;
        // A small cap separates from a bar when a transient dies away.
        for (i, (&peak, &bar)) in p.spectrum.peaks.iter().zip(&p.spectrum.bars).enumerate() {
            if (peak - bar) as f64 * range > 1. {
                Rect(
                    x + step * i as f64,
                    y + h - zero - range * peak as f64 - 2.,
                    width,
                    1.7,
                )
                .path(c, 0.85);
            }
        }
        c.set_source(sunset(x, w))?;
        c.fill()
    }

    fn frequencies(&self, c: &Context) {
        let Rect(x, _, w, _) = self.layout.graph();
        let step = (w - 4.5) / (BARS - 1) as f64;
        // Positions of the frequency labels after the overlay's 256 → 48 grouping.
        for (i, label) in [
            (0, "50"),
            (7, "500"),
            (17, "2k"),
            (27, "5k"),
            (36, "10k"),
            (46, "20k"),
        ] {
            let center = x + 2.25 + step * i as f64;
            SCALE.center(c, label, Rect(center - 15., 241., 30., 18.));
        }
    }

    pub fn timeline(&self, c: &Context, p: &Player) -> Painted {
        if self.dragging_file.is_some() || p.track.is_none() {
            return Ok(());
        }
        let pos = self.preview.unwrap_or(p.elapsed);
        let fraction = pos as f64 / p.duration.max(1) as f64;
        let end = timestamp(p.duration);
        let bounds = Seek.bounds(self.layout);
        let y = bounds.center().1;
        let (font, margin) = if self.mini() {
            (MINI_TIME, 14.)
        } else {
            (TIME, 28.)
        };
        font.color(PAPER)
            .draw(c, &timestamp(pos), margin, y, bounds.0 - margin - 2.);
        font.draw(
            c,
            &end,
            self.layout.window().2 - margin - font.width(c, &end),
            y,
            62.,
        );
        slider(c, bounds, fraction, self.hot(Seek), true)
    }

    fn transport(&self, c: &Context, p: &Player) -> Painted {
        let mini = self.mini();
        self.button(
            c,
            Repeat,
            Icon::Repeat,
            if mini { 19. } else { 23. },
            if p.repeat { ACCENT } else { MUTED },
        )?;
        if p.repeat {
            let (x, y) = Repeat.bounds(self.layout).center();
            Rect(x - 2., y + if mini { 12. } else { 16. }, 4., 4.).fill(c, 2., ACCENT, 1.)?;
        }
        self.queue_button(c, p.upcoming.len())?;
        let arrow = if mini { 21. } else { 26. };
        self.button(
            c,
            Back,
            if p.multiple() {
                Icon::Previous
            } else {
                Icon::Back
            },
            arrow,
            PAPER,
        )?;
        self.button(
            c,
            Toggle,
            if p.playing { Icon::Pause } else { Icon::Play },
            if mini { 19. } else { 25. },
            INK,
        )?;
        self.button(
            c,
            Forward,
            if p.multiple() {
                Icon::Next
            } else {
                Icon::Forward
            },
            arrow,
            if p.multiple() && p.upcoming.is_empty() {
                MUTED
            } else {
                PAPER
            },
        )?;
        let level = if p.muted { 0. } else { p.volume };
        self.button(
            c,
            Sound,
            Icon::Volume(level),
            if mini { 19. } else { 22. },
            SECONDARY,
        )?;
        let volume = Volume.bounds(self.layout);
        if self.hot(Volume) {
            let label = if mini {
                Rect(331., 114., 72., 16.)
            } else {
                Rect(516., 303., 96., 20.)
            };
            let font = if mini { MINI_TIME } else { TIME };
            font.center(c, &format!("{:.0}%", level * 100.), label);
        }
        slider(c, volume, level, self.hot(Volume), false)
    }

    pub fn draw(&mut self, c: &Context, p: &Player) -> Painted {
        let window = self.bounds(p.upcoming.len());
        c.save()?;
        window.path(c, 17.);
        c.clip();
        if let Some(track) = &p.track {
            window.fill(c, 0., BG, 1.)?;
            let cover = self.layout.cover();
            let (x, y) = cover.center();
            let halo = RadialGradient::new(x, y, 0., x, y, if self.mini() { 175. } else { 317. });
            halo.add_color_stop_rgba(0., 0.87, 0.43, 0.46, 0.27);
            halo.add_color_stop_rgba(1., 0.87, 0.43, 0.46, 0.);
            c.set_source(&halo)?;
            c.paint()?;
            let radius = if self.mini() { 10. } else { 15. };
            cover.image(c, radius, &track.cover)?;
            cover.inset(0.5).stroke(c, radius - 0.5, PAPER, 0.1)?;
            self.metadata(c, track)?;
            if !self.mini() {
                self.frequencies(c);
            }
            self.transport(c, p)?;
            if self.panel {
                self.draw_panel(c, p)?;
            }
        } else {
            self.welcome(c, p.error.as_deref())?;
        }
        self.header(c, p.track.is_some())?;
        if let Some(key) = self.focus {
            key.bounds(self.layout).inset(-2.5).stroke(
                c,
                if key == Toggle { 34. } else { 12. },
                LILAC,
                1.,
            )?;
        }
        window.inset(0.5).stroke(c, 16.5, PAPER, 0.12)?;
        if let Some(message) = self.notice {
            let toast = Rect(12., 9., (SMALL.width(c, message) + 26.).min(295.), 31.);
            toast.fill(c, 9., INK, 0.97)?;
            toast.inset(0.5).stroke(c, 9., ACCENT, 0.5)?;
            SMALL.color(PAPER).center(c, message, toast);
        }
        if let Some(intent) = self.dragging_file {
            self.drop_zones(c, window, p.track.is_some(), intent)?;
        }
        c.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_handles_long_files() {
        assert_eq!(timestamp(1_234), "0:01");
        assert_eq!(timestamp(36_000_000), "10:00:00");
    }
    #[test]
    fn controls_match_visible_state() {
        for layout in [Layout::Full, Layout::Mini] {
            let mut view = View::new(layout);
            for (loaded, panel) in [(false, false), (true, false), (true, true)] {
                view.panel = panel;
                for k in view.controls(loaded, 10) {
                    let (x, y) = k.bounds(layout).center();
                    assert_eq!(view.hit(loaded, 10, x, y), Some(k));
                    view.focus = Some(k);
                    view.focus = Some(view.next(loaded, 10, false));
                    assert_eq!(view.next(loaded, 10, true), k);
                }
            }
            let (x, y) = Toggle.bounds(layout).center();
            assert_eq!(view.hit(false, 0, x, y), None);
        }
    }
}
