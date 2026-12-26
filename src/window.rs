mod files;
mod mpris;

use crate::{
    ID,
    design::Rect,
    player::Player,
    queue::{self, Intent},
    spectrum,
    view::{
        Control::{self, *},
        Layout, View,
    },
};
use gtk::{
    gdk::{self, Key},
    gio,
    glib::{self, ControlFlow, Propagation, clone},
    prelude::*,
};
use std::fs;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
    time::Duration,
};

fn setting(name: &str) -> std::path::PathBuf {
    glib::user_config_dir().join("takt").join(name)
}

fn save_setting(name: &str, value: &str) {
    let path = setting(name);
    if let Err(e) = fs::create_dir_all(path.parent().unwrap()).and_then(|_| fs::write(&path, value))
    {
        eprintln!("Не удалось сохранить {name}: {e}");
    }
}

fn place(area: &gtk::DrawingArea, Rect(x, y, w, h): Rect) {
    area.set_margin_start(x as i32);
    area.set_margin_top(y as i32);
    area.set_content_width(w as i32);
    area.set_content_height(h as i32);
}

pub struct Window {
    window: gtk::ApplicationWindow,
    canvas: gtk::DrawingArea,
    graph: gtk::DrawingArea,
    timeline: gtk::DrawingArea,
    player: RefCell<Player>,
    view: RefCell<View>,
    watch: OnceCell<gst::bus::BusWatchGuard>,
    media: OnceCell<mpris::Media>,
    ticking: Cell<bool>,
    initial_volume: f64,
    probing: Cell<bool>,
    loader: files::Loader,
    track_id: Cell<u64>,
    pointer_y: Cell<f64>,
}

impl Window {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let layout = Layout::Mini;
        let canvas = gtk::DrawingArea::new();
        place(&canvas, layout.window());
        // Spectrum and timeline repaint independently of artwork and controls.
        let layers = gtk::Overlay::new();
        layers.set_child(Some(&canvas));
        let layer = |bounds| {
            let area = gtk::DrawingArea::builder()
                .halign(gtk::Align::Start)
                .valign(gtk::Align::Start)
                .can_target(false)
                .build();
            place(&area, bounds);
            layers.add_overlay(&area);
            area
        };
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Такт")
            .icon_name(ID)
            .resizable(false)
            .child(&layers)
            .css_classes(["takt"])
            .build();
        // Keep the compositor's shadow but let the canvas paint the whole window.
        window.set_titlebar(Some(&gtk::WindowHandle::builder().visible(false).build()));
        let style = gtk::CssProvider::new();
        style.load_from_string(
            "window.takt { background: transparent; border: 0; border-radius: 17px; }",
        );
        gtk::style_context_add_provider_for_display(
            &WidgetExt::display(&window),
            &style,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let mut player = Player::new().expect("Нужны плагины GStreamer для воспроизведения");
        if let Ok(saved) = fs::read_to_string(setting("volume"))
            && let Ok(volume) = saved.trim().parse::<f64>()
            && (0.0..=1.0).contains(&volume)
        {
            player.set_volume(volume);
        }
        let ui = Rc::new(Self {
            window,
            canvas,
            graph: layer(layout.graph()),
            probing: Cell::new(false),
            loader: files::Loader::default(),
            track_id: Cell::new(0),
            pointer_y: Cell::new(0.),
            timeline: layer(layout.timeline()),
            initial_volume: player.volume,
            player: RefCell::new(player),
            view: RefCell::new(View::new(layout)),
            watch: OnceCell::new(),
            media: OnceCell::new(),
            ticking: Cell::new(false),
        });
        ui.canvas.set_draw_func(clone!(
            #[weak]
            ui,
            move |_, c, _, _| {
                if let Err(e) = ui.view.borrow_mut().draw(c, &ui.player.borrow()) {
                    eprintln!("{e}");
                }
            }
        ));
        ui.graph.set_draw_func(clone!(
            #[weak]
            ui,
            move |_, c, _, _| {
                let rect = ui.view.borrow().layout.graph();
                c.translate(-rect.0, -rect.1);
                let _ = ui.view.borrow().graph(c, &ui.player.borrow());
            }
        ));
        ui.timeline.set_draw_func(clone!(
            #[weak]
            ui,
            move |_, c, _, _| {
                let rect = ui.view.borrow().layout.timeline();
                c.translate(-rect.0, -rect.1);
                let _ = ui.view.borrow().timeline(c, &ui.player.borrow());
            }
        ));
        let guard = ui
            .player
            .borrow()
            .bus()
            .add_watch_local(clone!(
                #[weak]
                ui,
                #[upgrade_or]
                ControlFlow::Break,
                move |_, message| {
                    let changed = ui.player.borrow_mut().message(message);
                    if changed {
                        ui.refresh();
                    }
                    ControlFlow::Continue
                }
            ))
            .unwrap();
        ui.watch.set(guard).ok();
        if let Some(connection) = app.dbus_connection() {
            match mpris::Media::register(&ui, connection) {
                Ok(media) => {
                    ui.media.set(media).ok();
                }
                Err(e) => eprintln!("MPRIS: {e}"),
            }
        }
        Self::pointer(&ui);
        Self::keyboard(&ui);
        Self::drop_target(&ui);
        ui
    }

    pub fn present(&self) {
        self.window.present()
    }

    pub fn shutdown(&self) {
        self.loader.cancel();
        let mut p = self.player.borrow_mut();
        p.stop();
        if p.volume != self.initial_volume {
            save_setting("volume", &format!("{:.3}\n", p.volume));
        }
    }

    fn set_layout(self: &Rc<Self>, layout: Layout) {
        let mut v = self.view.borrow_mut();
        let mut next = View::new(layout);
        next.panel = v.panel;
        next.offset = v.offset;
        next.durations = std::mem::take(&mut v.durations);
        *v = next;
        drop(v);
        self.canvas.set_cursor_from_name(None);
        place(&self.graph, layout.graph());
        place(&self.timeline, layout.timeline());
        self.refresh();
    }

    fn redraw(&self) {
        self.canvas.queue_draw();
        self.graph.queue_draw();
        self.timeline.queue_draw();
    }

    fn notify(self: &Rc<Self>, message: &'static str) {
        if self.player.borrow().track.is_none() {
            self.player.borrow_mut().error = Some(message.into());
        } else {
            self.view.borrow_mut().notice = Some(message);
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(Duration::from_secs(2), move || {
                if let Some(ui) = weak.upgrade()
                    && ui.view.borrow().notice == Some(message)
                {
                    ui.view.borrow_mut().notice = None;
                    ui.canvas.queue_draw();
                }
            });
        }
        self.redraw();
    }

    fn sync_panel(self: &Rc<Self>, p: &Player) {
        let mut v = self.view.borrow_mut();
        let count = p.upcoming.len();
        if p.track.is_none() {
            v.panel = false;
        }
        if self.track_id.replace(p.track_id) != p.track_id {
            v.offset = 0;
            v.pressed = None;
            v.preview = None;
        }
        v.scroll(count, 0);
        if let Some(key) = v.focus
            && !v.controls(p.track.is_some(), count).any(|k| k == key)
        {
            v.focus = Some(if p.track.is_some() { Queue } else { Choose });
        }
        let bounds = v.bounds(count);
        if self.canvas.content_height() != bounds.3 as i32
            || self.canvas.content_width() != bounds.2 as i32
        {
            place(&self.canvas, bounds);
            self.window
                .set_default_size(bounds.2 as i32, bounds.3 as i32);
        }

        self.probe_visible(&mut v, p);
    }

    fn refresh(self: &Rc<Self>) {
        let p = self.player.borrow();
        self.sync_panel(&p);
        if let Some(media) = self.media.get() {
            media.update(&p);
        }
        let title = p
            .track
            .as_ref()
            .map_or_else(|| "Такт".into(), |t| format!("{} — Такт", t.title));
        if self.window.title().as_deref() != Some(&title) {
            self.window.set_title(Some(&title));
        }
        self.redraw();
        if p.playing && !self.ticking.replace(true) {
            let ui = Rc::downgrade(self);
            glib::timeout_add_local(Duration::from_millis(spectrum::INTERVAL_MS), move || {
                let Some(ui) = ui.upgrade() else {
                    return ControlFlow::Break;
                };
                let mut p = ui.player.borrow_mut();
                if !p.playing {
                    ui.ticking.set(false);
                    return ControlFlow::Break;
                }
                let prev = p.elapsed;
                p.tick();
                ui.graph.queue_draw();
                if prev / 100 != p.elapsed / 100 {
                    ui.timeline.queue_draw();
                }
                ControlFlow::Continue
            });
        }
    }

    fn activate(self: &Rc<Self>, key: Control) {
        match key {
            Choose | Open => self.choose(Intent::Play),
            Folder => self.choose_folder(Intent::Play),
            AddFiles => self.choose(Intent::Append),
            AddFolder => self.choose_folder(Intent::Append),
            ContinueFolder => self.continue_folder(),
            Queue => {
                let mut v = self.view.borrow_mut();
                v.panel = !v.panel;
                v.offset = 0;
            }
            Resize => {
                let current = self.view.borrow().layout;
                self.set_layout(if current == Layout::Full {
                    Layout::Mini
                } else {
                    Layout::Full
                });
            }
            Minimize => self.window.minimize(),
            Close => {
                self.window.close();
                return;
            }
            _ => {
                let mut p = self.player.borrow_mut();
                match key {
                    Toggle | Seek => {
                        let play = !p.playing;
                        p.set_playing(play);
                    }
                    Repeat => p.repeat = !p.repeat,
                    Row(i) => p.jump(self.view.borrow().offset + i),
                    Remove(i) => {
                        p.upcoming.remove(self.view.borrow().offset + i);
                    }
                    Back if p.multiple() => p.previous(),
                    Forward if p.multiple() => p.next(),
                    Back => p.offset(-10000),
                    Forward => p.offset(10000),
                    Volume | Sound if p.volume == 0. => p.set_volume(0.25),
                    Volume | Sound => {
                        let mute = !p.muted;
                        p.mute(mute);
                    }
                    _ => unreachable!(),
                }
            }
        }
        self.refresh();
    }

    fn adjust_volume(&self, delta: f64) {
        let mut p = self.player.borrow_mut();
        let v = p.volume + delta;
        p.set_volume(v);
        if let Some(media) = self.media.get() {
            media.update(&p);
        }
        self.canvas.queue_draw();
    }

    fn hit(&self, x: f64, y: f64) -> Option<Control> {
        let p = self.player.borrow();
        self.view
            .borrow()
            .hit(p.track.is_some(), p.upcoming.len(), x, y)
    }

    fn motion(&self, x: f64, y: f64) {
        self.pointer_y.set(y);
        let hover = self.hit(x, y);
        let mut view = self.view.borrow_mut();
        if view.hover != hover {
            self.canvas.queue_draw();
            self.timeline.queue_draw();
            view.hover = hover;
            self.canvas.set_cursor_from_name(hover.map(|_| "pointer"));
        }
        match view.pressed {
            Some(Seek) => {
                view.preview = Some(
                    (Seek.bounds(view.layout).fraction(x) * self.player.borrow().duration as f64)
                        as u64,
                );
                self.timeline.queue_draw();
            }
            Some(Volume) => {
                self.player
                    .borrow_mut()
                    .set_volume(Volume.bounds(view.layout).fraction(x));
                self.canvas.queue_draw();
            }
            _ => {}
        }
    }

    fn pointer(ui: &Rc<Self>) {
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(clone!(
            #[weak]
            ui,
            move |_, x, y| ui.motion(x, y)
        ));
        motion.connect_leave(clone!(
            #[weak]
            ui,
            move |_| {
                ui.view.borrow_mut().hover = None;
                ui.redraw();
            }
        ));
        ui.canvas.add_controller(motion);
        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.connect_pressed(clone!(
            #[weak]
            ui,
            move |g, _, x, y| {
                let hit = ui.hit(x, y);
                {
                    let mut v = ui.view.borrow_mut();
                    v.focus = None;
                    v.pressed = hit;
                }
                ui.motion(x, y);
                ui.canvas.queue_draw();
                if hit.is_none()
                    && let Some(device) = g.current_event_device()
                    && let Some(top) = ui
                        .window
                        .surface()
                        .and_then(|s| s.dynamic_cast::<gdk::Toplevel>().ok())
                {
                    let (x, y) = g
                        .current_event()
                        .and_then(|ev| ev.position())
                        .unwrap_or((x, y));
                    top.begin_move(&device, 1, x, y, g.current_event_time());
                }
            }
        ));
        click.connect_released(clone!(
            #[weak]
            ui,
            move |_, _, x, y| {
                let layout = ui.view.borrow().layout;
                let press = ui.view.borrow_mut().pressed.take();
                ui.view.borrow_mut().preview = None;
                match press {
                    Some(Seek) => {
                        let mut p = ui.player.borrow_mut();
                        let ms = Seek.bounds(layout).fraction(x) * p.duration as f64;
                        if p.duration > 0 {
                            p.seek(ms as u64);
                        }
                    }
                    Some(Volume) => ui
                        .player
                        .borrow_mut()
                        .set_volume(Volume.bounds(layout).fraction(x)),
                    Some(Row(from)) => {
                        if let Some(Row(to)) = ui.hit(x, y) {
                            if from == to {
                                ui.activate(Row(from));
                            } else {
                                let offset = ui.view.borrow().offset;
                                ui.player.borrow_mut().move_item(offset + from, offset + to);
                                ui.refresh();
                            }
                        }
                    }
                    Some(k) if press == ui.hit(x, y) => ui.activate(k),
                    _ => {}
                }
                if matches!(press, Some(Seek | Volume)) {
                    ui.refresh();
                }
                ui.canvas.queue_draw();
            }
        ));
        click.connect_cancel(clone!(
            #[weak]
            ui,
            move |_, _| {
                let mut view = ui.view.borrow_mut();
                view.pressed = None;
                view.preview = None;
                ui.redraw();
            }
        ));
        ui.canvas.add_controller(click);
        let scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        scroll.connect_scroll(clone!(
            #[weak]
            ui,
            #[upgrade_or]
            Propagation::Proceed,
            move |_, _, dy| {
                let mut v = ui.view.borrow_mut();
                if v.panel && ui.pointer_y.get() >= v.layout.window().3 {
                    v.scroll(ui.player.borrow().upcoming.len(), dy as isize);
                    drop(v);
                    ui.refresh();
                } else if ui.player.borrow().track.is_some() {
                    drop(v);
                    ui.adjust_volume(-dy * 0.04);
                }
                Propagation::Stop
            }
        ));
        ui.canvas.add_controller(scroll);
    }

    fn keyboard(ui: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(clone!(
            #[weak]
            ui,
            #[upgrade_or]
            Propagation::Proceed,
            move |_, key, _, state| {
                let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
                let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
                let loaded = ui.player.borrow().track.is_some();
                let focus = ui.view.borrow().focus;
                match key.to_lower() {
                    Key::o | Key::Cyrillic_shcha if ctrl => {
                        ui.choose(if shift { Intent::Append } else { Intent::Play })
                    }
                    Key::l | Key::Cyrillic_de if ctrl => {
                        ui.choose_folder(if shift { Intent::Append } else { Intent::Play })
                    }
                    Key::m | Key::Cyrillic_softsign if ctrl => ui.activate(Resize),
                    Key::q | Key::Cyrillic_shorti if ctrl => ui.window.close(),
                    Key::Tab | Key::ISO_Left_Tab => {
                        let mut v = ui.view.borrow_mut();
                        v.focus = Some(v.next(loaded, ui.player.borrow().upcoming.len(), shift));
                    }
                    Key::Escape if ui.view.borrow().panel => ui.activate(Queue),
                    Key::Escape => ui.view.borrow_mut().focus = None,
                    Key::Return | Key::KP_Enter => {
                        ui.activate(focus.unwrap_or(if loaded { Toggle } else { Choose }))
                    }
                    Key::space if !loaded => ui.choose(Intent::Play),
                    _ if !loaded => return Propagation::Proceed,
                    Key::q | Key::Cyrillic_shorti => ui.activate(Queue),
                    Key::AudioNext => ui.player.borrow_mut().next(),
                    Key::AudioPrev => ui.player.borrow_mut().previous(),
                    Key::Left if shift => ui.player.borrow_mut().previous(),
                    Key::Right if shift => ui.player.borrow_mut().next(),
                    Key::Page_Up | Key::Page_Down if ui.view.borrow().panel => {
                        ui.view.borrow_mut().scroll(
                            ui.player.borrow().upcoming.len(),
                            if key == Key::Page_Up { -5 } else { 5 },
                        );
                    }
                    Key::space | Key::AudioPlay => ui.activate(Toggle),
                    Key::AudioPause => ui.player.borrow_mut().set_playing(false),
                    Key::m | Key::Cyrillic_softsign | Key::AudioMute => ui.activate(Sound),
                    Key::r | Key::Cyrillic_ka => ui.activate(Repeat),
                    Key::Left if focus == Some(Volume) => ui.adjust_volume(-0.05),
                    Key::Right if focus == Some(Volume) => ui.adjust_volume(0.05),
                    Key::Left => ui.player.borrow_mut().offset(-5000),
                    Key::Right => ui.player.borrow_mut().offset(5000),
                    Key::Home => ui.player.borrow_mut().seek(0),
                    Key::Up => ui.adjust_volume(0.05),
                    Key::Down => ui.adjust_volume(-0.05),
                    _ => return Propagation::Proceed,
                }
                ui.refresh();
                Propagation::Stop
            }
        ));
        ui.window.add_controller(keys);
    }

    fn drop_intent(&self, x: f64) -> Intent {
        if self.player.borrow().track.is_some() && x >= self.view.borrow().layout.window().2 / 2. {
            Intent::Append
        } else {
            Intent::Play
        }
    }

    fn drop_target(ui: &Rc<Self>) {
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.set_types(&[gdk::FileList::static_type(), gio::File::static_type()]);
        let highlight = clone!(
            #[weak]
            ui,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |_: &gtk::DropTarget, x: f64, _: f64| {
                let intent = ui.drop_intent(x);
                if ui.view.borrow_mut().dragging_file.replace(intent) != Some(intent) {
                    ui.redraw();
                }
                gdk::DragAction::COPY
            }
        );
        drop.connect_enter(highlight.clone());
        drop.connect_motion(highlight);
        drop.connect_leave(clone!(
            #[weak]
            ui,
            move |_| {
                ui.view.borrow_mut().dragging_file = None;
                ui.redraw();
            }
        ));
        drop.connect_drop(clone!(
            #[weak]
            ui,
            #[upgrade_or]
            false,
            move |_, value, x, _| {
                ui.view.borrow_mut().dragging_file = None;
                let files = if let Ok(list) = value.get::<gdk::FileList>() {
                    list.files()
                } else if let Ok(file) = value.get::<gio::File>() {
                    vec![file]
                } else {
                    return false;
                };
                ui.open(&files, ui.drop_intent(x));
                true
            }
        ));
        ui.canvas.add_controller(drop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(ms: u64) {
        let loop_ = glib::MainLoop::new(None, false);
        glib::timeout_add_local_once(
            Duration::from_millis(ms),
            clone!(
                #[strong]
                loop_,
                move || loop_.quit()
            ),
        );
        loop_.run();
    }

    #[test]
    #[ignore = "requires a display and TAKT_TEST_AUDIO"]
    fn window_smoke() {
        gtk::init().unwrap();
        gst::init().unwrap();
        let app = gtk::Application::new(Some(ID), gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        let ui = Window::new(&app);
        ui.player.borrow_mut().mute(true);
        let initial = ui.view.borrow().layout;
        let paintable = gtk::WidgetPaintable::new(Some(&ui.window));
        ui.set_layout(Layout::Mini);
        ui.present();
        wait(180);
        let capture = |name| {
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(
                &snapshot,
                ui.window.width() as f64,
                ui.window.height() as f64,
            );
            let texture = ui
                .window
                .renderer()
                .unwrap()
                .render_texture(snapshot.to_node().expect(name), None);
            texture.save_to_png(format!("target/{name}.png")).unwrap();
        };
        capture("window-mini-idle");
        ui.activate(Resize);
        wait(150);
        capture("window-idle");
        let file = gio::File::for_path(std::env::var("TAKT_TEST_AUDIO").unwrap());
        ui.open(std::slice::from_ref(&file), Intent::Play);
        wait(700);
        assert!(ui.player.borrow().elapsed > 0);
        capture("window-player");
        let clicks = ui
            .canvas
            .observe_controllers()
            .iter::<glib::Object>()
            .find_map(|c| c.ok()?.downcast::<gtk::GestureClick>().ok())
            .unwrap();
        let click = |x: f64, y: f64| {
            clicks.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
            clicks.emit_by_name::<()>("released", &[&1i32, &x, &y]);
        };
        let elapsed = ui.player.borrow().elapsed;
        click(526., 29.);
        wait(180);
        assert_eq!((ui.canvas.width(), ui.canvas.height()), (416, 166));
        assert!(ui.player.borrow().elapsed > elapsed);
        capture("window-mini");
        click(208., 138.);
        wait(60);
        assert!(!ui.player.borrow().playing);
        click(208., 105.);
        assert_eq!(ui.player.borrow().elapsed, ui.player.borrow().duration / 2);
        click(63., 138.);
        assert!(ui.player.borrow().repeat);
        click(333., 22.);
        wait(150);
        assert_eq!((ui.canvas.width(), ui.canvas.height()), (640, 384));
        assert!(ui.player.borrow().repeat);
        let keys = ui
            .window
            .observe_controllers()
            .iter::<glib::Object>()
            .find_map(|c| {
                c.ok()?
                    .downcast::<gtk::EventControllerKey>()
                    .ok()
                    .filter(|k| k.propagation_phase() == gtk::PropagationPhase::Capture)
            })
            .unwrap();
        assert!(keys.emit_by_name::<bool>(
            "key-pressed",
            &[&Key::space, &0u32, &gdk::ModifierType::empty()]
        ));
        wait(200);
        assert!(ui.player.borrow().playing);
        assert!(keys.emit_by_name::<bool>(
            "key-pressed",
            &[&Key::m, &0u32, &gdk::ModifierType::CONTROL_MASK]
        ));
        assert_eq!(ui.view.borrow().layout, Layout::Mini);
        assert!(ui.player.borrow().muted);
        wait(150);
        click(63., 138.);
        click(208., 138.);
        let current = ui.player.borrow().track_id;
        let drop = ui
            .canvas
            .observe_controllers()
            .iter::<glib::Object>()
            .find_map(|c| c.ok()?.downcast::<gtk::DropTarget>().ok())
            .unwrap();
        let send = |x: f64, files: &[gio::File]| {
            let list = gdk::FileList::from_array(files);
            let value = glib::BoxedValue(list.to_value());
            assert!(drop.emit_by_name::<bool>("drop", &[&value, &x, &80f64]));
        };
        drop.emit_by_name::<gdk::DragAction>("enter", &[&80f64, &80f64]);
        drop.emit_by_name::<gdk::DragAction>("motion", &[&300f64, &80f64]);
        wait(120);
        capture("window-drop");
        let files = std::env::var("TAKT_TEST_FOLDER")
            .map(|path| vec![gio::File::for_path(path)])
            .unwrap_or_else(|_| vec![file.clone(); 8]);
        send(300., &files);
        wait(100);
        assert_eq!(ui.player.borrow().track_id, current);
        assert!(!ui.player.borrow().playing);
        assert_eq!(ui.player.borrow().upcoming.len(), 8);
        click(108., 138.);
        wait(240);
        assert_eq!(ui.canvas.height(), 423);
        capture("window-queue");
        let key = |k: Key| {
            assert!(
                keys.emit_by_name::<bool>("key-pressed", &[&k, &0u32, &gdk::ModifierType::empty()])
            );
        };
        key(Key::Page_Down);
        assert_eq!(ui.view.borrow().offset, 2);
        key(Key::Page_Up);
        assert_eq!(ui.view.borrow().offset, 0);
        let first = ui.player.borrow().upcoming[0].clone();
        clicks.emit_by_name::<()>("pressed", &[&1i32, &120f64, &230f64]);
        ui.motion(120., 300.);
        clicks.emit_by_name::<()>("released", &[&1i32, &120f64, &300f64]);
        assert_eq!(ui.player.borrow().upcoming[2], first);
        click(385., 299.);
        assert_eq!(ui.player.borrow().upcoming.len(), 7);
        click(125., 265.);
        assert_eq!(ui.player.borrow().upcoming.len(), 5);
        click(157., 138.);
        assert_eq!(ui.player.borrow().upcoming.len(), 6);
        click(259., 138.);
        assert_eq!(ui.player.borrow().upcoming.len(), 5);
        click(333., 22.);
        wait(180);
        assert_eq!(ui.canvas.height(), 607);
        capture("window-queue-full");
        // A new open supersedes an unfinished import.
        send(390., &files);
        send(20., std::slice::from_ref(&file));
        wait(140);
        assert!(!ui.player.borrow().multiple());
        assert_eq!(ui.canvas.height(), 384);
        if files.len() == 1 {
            let album = queue::expand(vec![files[0].path().unwrap()]);
            ui.open(&[gio::File::for_path(&album[2])], Intent::Play);
            wait(100);
            key(Key::q);
            ui.activate(ContinueFolder);
            ui.open(std::slice::from_ref(&file), Intent::Append);
            wait(150);
            let mut expected = album[3..].to_vec();
            expected.push(file.path().unwrap());
            assert_eq!(ui.player.borrow().upcoming, expected);
            key(Key::Escape);
            assert!(!ui.view.borrow().panel);
        }
        ui.set_layout(initial);
        ui.window.close();
        ui.shutdown();
    }
}
