use super::*;

const VISIBLE: usize = 6;

impl View {
    pub fn bounds(&self, count: usize) -> Rect {
        let mut bounds = self.layout.window();
        if self.panel {
            bounds.3 += 53. + count.min(VISIBLE) as f64 * 34.;
        }
        bounds
    }

    pub fn controls(&self, loaded: bool, count: usize) -> impl Iterator<Item = Control> + use<> {
        let panel = loaded && self.panel;
        let rows = if panel { count.min(VISIBLE) } else { 0 };
        Control::controls(loaded)
            .iter()
            .copied()
            .chain(
                [AddFiles, AddFolder, ContinueFolder]
                    .into_iter()
                    .filter(move |_| panel),
            )
            .chain((0..rows).flat_map(|i| [Row(i), Remove(i)]))
    }

    pub fn hit(&self, loaded: bool, count: usize, x: f64, y: f64) -> Option<Control> {
        self.controls(loaded, count)
            .find(|key| key.bounds(self.layout).contains(x, y))
    }

    pub fn next(&self, loaded: bool, count: usize, reverse: bool) -> Control {
        let controls = self.controls(loaded, count).collect::<Vec<_>>();
        let len = controls.len();
        let index = controls.iter().position(|k| Some(*k) == self.focus);
        let n = if reverse {
            index.unwrap_or(0) + len - 1
        } else {
            index.map_or(0, |i| i + 1)
        };
        controls[n % len]
    }

    pub fn visible(&self, count: usize) -> std::ops::Range<usize> {
        if self.panel {
            self.offset..(self.offset + VISIBLE).min(count)
        } else {
            0..0
        }
    }

    pub fn scroll(&mut self, count: usize, step: isize) {
        self.offset = self
            .offset
            .saturating_add_signed(step)
            .min(count.saturating_sub(VISIBLE));
    }

    pub(super) fn queue_button(&self, c: &Context, count: usize) -> Painted {
        let rect = Queue.bounds(self.layout);
        let (x, y) = rect.center();
        let color = if self.panel || count > 0 {
            ACCENT
        } else {
            SECONDARY
        };
        if self.hot(Queue) || self.panel {
            rect.fill(c, 11., color, if self.hot(Queue) { 0.15 } else { 0.08 })?;
        }
        let size = if self.mini() { 20. } else { 24. };
        if count == 0 {
            return Icon::Queue.draw(c, (x, y), size, color);
        }
        let label = if count > 99 {
            "99+".into()
        } else {
            count.to_string()
        };
        let shift = (TAG.width(c, &label) + 4.) / 2.;
        Icon::Queue.draw(c, (x - shift, y), size, color)?;
        TAG.draw(c, &label, x - shift + size / 2. + 3., y, 24.);
        Ok(())
    }

    pub(super) fn draw_panel(&self, c: &Context, p: &Player) -> Painted {
        let Rect(_, _, width, top) = self.layout.window();
        let count = p.upcoming.len();
        Rect(14., top, width - 28., 1.).fill(c, 0., PAPER, 0.10)?;
        BUTTON.color(PAPER).draw(c, "Далее", 16., top + 24., 56.);
        for (key, text) in [
            (AddFiles, "+ Файлы"),
            (AddFolder, "+ Папка"),
            (ContinueFolder, "Продолжить из папки"),
        ] {
            let rect = key.bounds(self.layout);
            let hot = self.hot(key);
            rect.fill(
                c,
                9.,
                if hot { ACCENT } else { PAPER },
                if hot { 0.15 } else { 0.055 },
            )?;
            SMALL
                .color(if hot { ACCENT } else { PAPER })
                .center(c, text, rect);
        }
        for (i, index) in self.visible(count).enumerate() {
            let row = Row(i).bounds(self.layout);
            let close = Remove(i).bounds(self.layout);
            let path = &p.upcoming[index];
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let y = row.center().1;
            let target =
                self.hover == Some(Row(i)) && matches!(self.pressed, Some(Row(j)) if j != i);
            if self.hot(Row(i)) || self.hot(Remove(i)) {
                Rect(row.0, row.1, width - 22., row.3).fill(
                    c,
                    9.,
                    if target { ACCENT } else { PAPER },
                    0.07,
                )?;
            }
            if let Some(Row(start)) = self.pressed
                && target
            {
                let edge = if start < i { row.1 + row.3 } else { row.1 };
                Rect(16., edge - 1., width - 32., 2.).fill(c, 1., ACCENT, 1.)?;
            }
            let number = Rect(10., row.1, 38., row.3);
            if self.hover == Some(Row(i)) && self.pressed.is_none() {
                Icon::Play.draw(c, number.center(), 13., ACCENT)?;
            } else {
                MINI_TIME
                    .color(MUTED)
                    .center(c, &(index + 1).to_string(), number);
            }
            SMALL.color(PAPER).draw(c, &name, 50., y, width - 166.);
            if let Some(Some(ms)) = self.durations.get(path) {
                let time = timestamp(*ms);
                MINI_TIME.draw(c, &time, width - 52. - MINI_TIME.width(c, &time), y, 65.);
            }
            Icon::Close.draw(
                c,
                close.center(),
                16.,
                if self.hot(Remove(i)) { ACCENT } else { MUTED },
            )?;
        }
        if count > VISIBLE {
            let height = 34. * VISIBLE as f64;
            let thumb = (height * VISIBLE as f64 / count as f64).max(16.);
            let offset = self.offset as f64 / (count - VISIBLE) as f64 * (height - thumb);
            Rect(width - 7., top + 48. + offset, 3., thumb).fill(c, 1.5, SECONDARY, 0.5)?;
        }
        Ok(())
    }

    pub(super) fn drop_zones(
        &self,
        c: &Context,
        window: Rect,
        loaded: bool,
        intent: Intent,
    ) -> Painted {
        window.fill(c, 17., BG, 0.94)?;
        let w = if loaded { window.2 / 2. } else { window.2 };
        for (zone, x, icon, title) in [
            (Intent::Play, 0., Icon::Play, "Играть сейчас"),
            (Intent::Append, w, Icon::Queue, "В очередь"),
        ] {
            if !loaded && zone == Intent::Append {
                break;
            }
            let rect = Rect(x, 0., w, window.3).inset(9.5);
            let color = if zone == intent { ACCENT } else { SECONDARY };
            if zone == intent {
                rect.fill(c, 11., ACCENT, 0.09)?;
            }
            rect.stroke(c, 11., color, if zone == intent { 0.86 } else { 0.25 })?;
            let (cx, cy) = rect.center();
            icon.draw(c, (cx, cy - 18.), 29., color)?;
            MINI_TITLE
                .color(color)
                .center(c, title, Rect(x, cy + 4., w, 32.));
        }
        Ok(())
    }
}
