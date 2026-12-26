pub mod graphics;
mod instance;
pub mod text;

use crate::{
    player::Player,
    queue::{self, Intent},
    spectrum::INTERVAL_MS,
    view::{
        Control::{self, *},
        Layout, View,
    },
};
use graphics::Context;
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    platform::windows::{CornerPreference, IconExtWindows, WindowAttributesExtWindows},
    window::{CursorIcon, Icon, Window, WindowId},
};

enum Event {
    Open(Intent, Vec<PathBuf>),
    Ready(u64, Intent, Vec<PathBuf>),
    Durations(Vec<(PathBuf, Option<u64>)>),
    Media(u16),
}
enum Selection {
    Files(Vec<PathBuf>),
    Rest(PathBuf),
}
type Request = (u64, Intent, Selection);

fn loader(events: EventLoopProxy<Event>) -> mpsc::Sender<Request> {
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        for (generation, intent, selection) in rx {
            let paths = match selection {
                Selection::Files(paths) => queue::expand(paths),
                Selection::Rest(path) => queue::remaining(&path),
            };
            if events
                .send_event(Event::Ready(generation, intent, paths))
                .is_err()
            {
                break;
            }
        }
    });
    tx
}

fn volume_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Takt")
            .join("volume"),
    )
}
fn initial_volume() -> f64 {
    volume_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| (0.0..=1.0).contains(v))
        .unwrap_or(0.75)
}

struct App {
    events: EventLoopProxy<Event>,
    requests: mpsc::Sender<Request>,
    generation: u64,
    screen: Option<Screen>,
    player: Player,
    initial: f64,
    view: View,
    mods: ModifiersState,
    mouse: (f64, f64),
    drops: Vec<PathBuf>,
    notice_until: Option<Instant>,
    probing: bool,
    next_frame: Instant,
    last_track: u64,
}

struct Screen {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    backdrop: Option<Vec<u32>>,
    size: PhysicalSize<u32>,
}

impl Screen {
    fn new(loop_: &ActiveEventLoop, events: EventLoopProxy<Event>) -> Self {
        let icon = Icon::from_resource(1, Some(PhysicalSize::new(32, 32))).ok();
        let config = Window::default_attributes()
            .with_title("Такт")
            .with_class_name(instance::CLASS)
            .with_window_icon(icon.clone())
            .with_taskbar_icon(icon)
            .with_decorations(false)
            .with_resizable(false)
            .with_undecorated_shadow(false)
            .with_corner_preference(CornerPreference::Round)
            .with_inner_size(LogicalSize::new(416., 166.))
            .with_visible(false);
        let window = Arc::new(loop_.create_window(config).unwrap());
        instance::attach(&window, events);
        let ctx = softbuffer::Context::new(window.clone()).unwrap();
        let surface = softbuffer::Surface::new(&ctx, window.clone()).unwrap();
        Self {
            window,
            surface,
            backdrop: None,
            size: PhysicalSize::new(0, 0),
        }
    }

    fn draw(&mut self, view: &mut View, p: &Player) -> Result<(), softbuffer::SoftBufferError> {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (size.width.try_into().ok(), size.height.try_into().ok()) else {
            return Ok(());
        };
        if size != self.size {
            self.size = size;
            self.backdrop = None;
            self.surface.resize(w, h)?;
        }
        let c = Context::new(
            size.width as i32,
            size.height as i32,
            self.window.scale_factor() as f32,
        );
        if let Some(bg) = &self.backdrop {
            c.target.borrow_mut().get_data_mut().copy_from_slice(bg);
        } else {
            view.draw(&c, p).unwrap();
            self.backdrop = Some(c.target.borrow().get_data().to_vec());
        }
        view.graph(&c, p).unwrap();
        view.timeline(&c, p).unwrap();
        let mut frame = self.surface.buffer_mut()?;
        for (dest, src) in frame.iter_mut().zip(c.target.borrow().get_data()) {
            *dest = src & 0x00ff_ffff;
        }
        frame.present()
    }
}

impl App {
    fn load(&mut self, intent: Intent, selection: Selection) {
        if intent == Intent::Play {
            self.generation += 1;
        }
        let _ = self.requests.send((self.generation, intent, selection));
    }
    fn probe(&mut self) {
        let v = &mut self.view;
        let items = &self.player.upcoming;
        let visible = v.visible(items.len());
        v.durations
            .retain(|p, _| visible.clone().any(|i| items[i] == *p));
        if self.probing {
            return;
        }
        let missing: Vec<_> = visible
            .map(|i| &items[i])
            .filter(|p| !v.durations.contains_key(*p))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        self.probing = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let data = missing
                .into_iter()
                .map(|p| {
                    let ms = queue::duration(&p);
                    (p, ms)
                })
                .collect();
            let _ = events.send_event(Event::Durations(data));
        });
    }
    fn refresh(&mut self) {
        let count = self.player.upcoming.len();
        let loaded = self.player.track.is_some();
        let v = &mut self.view;
        if !loaded {
            v.panel = false;
        }
        if self.last_track != self.player.track_id {
            self.last_track = self.player.track_id;
            v.offset = 0;
            v.pressed = None;
            v.preview = None;
        }
        v.scroll(count, 0);
        if let Some(key) = v.focus
            && !v.controls(loaded, count).any(|k| k == key)
        {
            v.focus = None;
        }
        if let Some(screen) = &mut self.screen {
            let window = &screen.window;
            let name = self
                .player
                .track
                .as_ref()
                .map_or_else(|| "Такт".into(), |t| format!("{} — Такт", t.title));
            window.set_title(&name);
            let bounds = v.bounds(count);
            let size =
                LogicalSize::new(bounds.2, bounds.3).to_physical::<u32>(window.scale_factor());
            if window.inner_size() != size && window.is_minimized() != Some(true) {
                let _ = window.request_inner_size(size);
            }
        }
        self.probe();
        self.redraw();
    }
    fn redraw(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.backdrop = None;
            screen.window.request_redraw();
        }
    }
    fn choose(&self, intent: Intent, folder: bool) {
        let events = self.events.clone();
        let window = self.screen.as_ref().unwrap().window.clone();
        std::thread::spawn(move || {
            let dialog = rfd::FileDialog::new().set_parent(window.as_ref());
            let paths = if folder {
                dialog
                    .set_title("Выберите папку")
                    .pick_folder()
                    .map(|p| vec![p])
            } else {
                dialog
                    .set_title(if intent == Intent::Play {
                        "Открыть аудиофайлы"
                    } else {
                        "Добавить в очередь"
                    })
                    .add_filter("Аудиофайлы", queue::AUDIO)
                    .add_filter("Все файлы", &["*"])
                    .pick_files()
            };
            if let Some(paths) = paths {
                let _ = events.send_event(Event::Open(intent, paths));
            }
        });
    }
    fn activate(&mut self, key: Control, loop_: &ActiveEventLoop) {
        let p = &mut self.player;
        let v = &mut self.view;
        match key {
            Close => loop_.exit(),
            Minimize => self.screen.as_ref().unwrap().window.set_minimized(true),
            Resize => {
                let mut next = View::new(if v.layout == Layout::Mini {
                    Layout::Full
                } else {
                    Layout::Mini
                });
                next.panel = v.panel;
                next.offset = v.offset;
                next.durations = std::mem::take(&mut v.durations);
                *v = next;
            }
            Choose | Open => self.choose(Intent::Play, false),
            Folder => self.choose(Intent::Play, true),
            AddFiles => self.choose(Intent::Append, false),
            AddFolder => self.choose(Intent::Append, true),
            ContinueFolder => {
                if let Some(path) = p.track.as_ref().map(|t| t.path.clone()) {
                    self.load(Intent::Append, Selection::Rest(path));
                }
            }
            Queue => {
                v.panel = !v.panel;
                v.offset = 0;
            }
            Row(i) => p.jump(v.offset + i),
            Remove(i) => {
                p.upcoming.remove(v.offset + i);
            }
            Toggle | Seek => p.set_playing(!p.playing),
            Repeat => p.repeat = !p.repeat,
            Back if p.multiple() => p.previous(),
            Forward if p.multiple() => p.next(),
            Back => p.offset(-10000),
            Forward => p.offset(10000),
            Volume | Sound if p.volume == 0. => p.set_volume(0.25),
            Volume | Sound => p.mute(!p.muted),
        }
        self.refresh();
    }
    fn key(&mut self, key: KeyCode, loop_: &ActiveEventLoop) {
        use KeyCode::*;
        let (ctrl, shift) = (self.mods.control_key(), self.mods.shift_key());
        let p = &mut self.player;
        let v = &mut self.view;
        let loaded = p.track.is_some();
        let count = p.upcoming.len();
        match key {
            KeyQ if ctrl => loop_.exit(),
            KeyO | KeyL if ctrl => self.choose(
                if shift { Intent::Append } else { Intent::Play },
                key == KeyL,
            ),
            KeyM if ctrl => self.activate(Resize, loop_),
            Tab => v.focus = Some(v.next(loaded, count, shift)),
            Enter | NumpadEnter => {
                let key = v.focus.unwrap_or(if loaded { Toggle } else { Choose });
                self.activate(key, loop_);
            }
            Escape if v.panel => self.activate(Queue, loop_),
            Escape => v.focus = None,
            Space if !loaded => self.activate(Choose, loop_),
            _ if !loaded => return,
            KeyQ => self.activate(Queue, loop_),
            Space => p.set_playing(!p.playing),
            KeyM => self.activate(Sound, loop_),
            KeyR => p.repeat = !p.repeat,
            Home => p.seek(0),
            PageUp | PageDown if v.panel => v.scroll(count, if key == PageUp { -5 } else { 5 }),
            ArrowLeft if shift => p.previous(),
            ArrowRight if shift => p.next(),
            ArrowUp => p.set_volume(p.volume + 0.05),
            ArrowDown => p.set_volume(p.volume - 0.05),
            ArrowLeft | ArrowRight if v.focus == Some(Volume) => {
                p.set_volume(p.volume + if key == ArrowLeft { -0.05 } else { 0.05 })
            }
            ArrowLeft => p.offset(-5000),
            ArrowRight => p.offset(5000),
            _ => return,
        }
        self.refresh();
    }
    fn motion(&mut self, x: f64, y: f64) {
        self.mouse = (x, y);
        let v = &mut self.view;
        let p = &mut self.player;
        let hit = v.hit(p.track.is_some(), p.upcoming.len(), x, y);
        if v.hover != hit {
            v.hover = hit;
            self.screen
                .as_ref()
                .unwrap()
                .window
                .set_cursor(if hit.is_some() {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                });
        } else if !matches!(v.pressed, Some(Seek | Volume)) {
            return;
        }
        match v.pressed {
            Some(Seek) => {
                v.preview = Some((Seek.bounds(v.layout).fraction(x) * p.duration as f64) as u64)
            }
            Some(Volume) => p.set_volume(Volume.bounds(v.layout).fraction(x)),
            _ => {}
        }
        self.redraw();
    }
    fn button(&mut self, state: ElementState, loop_: &ActiveEventLoop) {
        let (x, y) = self.mouse;
        let v = &mut self.view;
        let p = &mut self.player;
        let hit = v.hit(p.track.is_some(), p.upcoming.len(), x, y);
        if state == ElementState::Pressed {
            v.pressed = hit;
            v.focus = None;
            if hit.is_none() {
                let _ = self.screen.as_ref().unwrap().window.drag_window();
            }
            self.motion(x, y);
        } else {
            v.preview = None;
            match (v.pressed.take(), hit) {
                (Some(Seek), _) => {
                    p.seek((Seek.bounds(v.layout).fraction(x) * p.duration as f64) as u64)
                }
                (Some(Volume), _) => p.set_volume(Volume.bounds(v.layout).fraction(x)),
                (Some(Row(i)), Some(Row(j))) if i != j => p.move_item(v.offset + i, v.offset + j),
                (Some(key), Some(released)) if key == released => self.activate(key, loop_),
                _ => {}
            }
        }
        self.refresh();
    }
    fn drop_intent(&self) -> Intent {
        let x = instance::cursor(&self.screen.as_ref().unwrap().window)
            .unwrap_or(self.mouse)
            .0;
        if self.player.track.is_some() && x >= self.view.layout.window().2 / 2. {
            Intent::Append
        } else {
            Intent::Play
        }
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, loop_: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        self.screen = Some(Screen::new(loop_, self.events.clone()));
        self.refresh();
        self.screen.as_ref().unwrap().window.set_visible(true);
    }
    fn user_event(&mut self, _loop_: &ActiveEventLoop, event: Event) {
        match event {
            Event::Open(intent, files) => {
                if (intent == Intent::Play || files.is_empty())
                    && let Some(s) = &self.screen
                {
                    s.window.set_minimized(false);
                    s.window.focus_window();
                }
                if !files.is_empty() {
                    self.load(intent, Selection::Files(files));
                }
            }
            Event::Ready(id, intent, files) => {
                if id != self.generation {
                    return;
                }
                if files.is_empty() {
                    let msg = "Нет доступных аудиофайлов";
                    if self.player.track.is_some() {
                        self.view.notice = Some(msg);
                        self.notice_until = Some(Instant::now() + Duration::from_secs(2));
                    } else {
                        self.player.error = Some(msg.into());
                    }
                } else {
                    if intent == Intent::Play {
                        self.view = View::new(self.view.layout);
                    }
                    self.view.notice = None;
                    self.player.submit(files, intent);
                }
            }
            Event::Durations(data) => {
                self.probing = false;
                self.view.durations.extend(data);
            }
            Event::Media(cmd) => match cmd {
                11 => self.player.next(),
                12 => self.player.previous(),
                13 => {
                    self.generation += 1;
                    self.player.stop();
                }
                14 => self.player.set_playing(!self.player.playing),
                46 | 47 => self.player.set_playing(cmd == 46),
                _ => {}
            },
        }
        self.refresh();
    }
    fn window_event(&mut self, loop_: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => loop_.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(err) = screen.draw(&mut self.view, &self.player) {
                    eprintln!("{err}");
                }
            }
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::ScaleFactorChanged { .. } => self.refresh(),
            WindowEvent::ModifiersChanged(mods) => self.mods = mods.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                if let PhysicalKey::Code(code) = event.physical_key
                    && (!event.repeat
                        || matches!(
                            code,
                            KeyCode::ArrowLeft
                                | KeyCode::ArrowRight
                                | KeyCode::ArrowUp
                                | KeyCode::ArrowDown
                        ))
                {
                    self.key(code, loop_);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let pos = position.to_logical::<f64>(screen.window.scale_factor());
                self.motion(pos.x, pos.y);
            }
            WindowEvent::CursorLeft { .. } => {
                self.view.hover = None;
                self.redraw();
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => self.button(state, loop_),
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 40.,
                };
                if self.view.panel && self.mouse.1 >= self.view.layout.window().3 {
                    self.view
                        .scroll(self.player.upcoming.len(), -dy.round() as isize);
                } else if self.player.track.is_some() {
                    self.player.set_volume(self.player.volume + dy * 0.04);
                }
                self.refresh();
            }
            WindowEvent::HoveredFile(_) => {
                self.view.dragging_file = Some(self.drop_intent());
                self.redraw();
            }
            WindowEvent::HoveredFileCancelled => {
                self.view.dragging_file = None;
                self.redraw();
            }
            WindowEvent::DroppedFile(path) => self.drops.push(path),
            WindowEvent::Focused(false) => {
                self.view.pressed = None;
                self.view.preview = None;
                self.mods = ModifiersState::default();
                self.redraw();
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, loop_: &ActiveEventLoop) {
        let now = Instant::now();
        if !self.drops.is_empty() {
            let files = std::mem::take(&mut self.drops);
            self.view.dragging_file = None;
            self.load(self.drop_intent(), Selection::Files(files));
            self.redraw();
        }
        if self.notice_until.is_some_and(|t| t <= now) {
            self.notice_until = None;
            self.view.notice = None;
            self.redraw();
        }
        let active = self.player.playing || self.view.dragging_file.is_some();
        if active && now >= self.next_frame {
            self.next_frame = now + Duration::from_millis(INTERVAL_MS);
            if self.view.dragging_file.is_some() {
                let intent = self.drop_intent();
                if self.view.dragging_file.replace(intent) != Some(intent) {
                    self.redraw();
                }
            }
            self.player.tick();
            if self.player.track_id != self.last_track || !self.player.playing {
                self.refresh();
            } else if let Some(s) = &self.screen {
                s.window.request_redraw();
            }
        }
        let wake = if active {
            Some(self.next_frame)
        } else {
            self.notice_until
        };
        loop_.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.player.stop();
        if self.initial != self.player.volume
            && let Some(path) = volume_path()
        {
            let _ = fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| fs::write(path, format!("{:.3}\n", self.player.volume)));
        }
    }
}

pub fn run() {
    let (intent, paths) = instance::args();
    let Some(_instance) = instance::acquire(intent, &paths) else {
        return;
    };
    let loop_ = EventLoop::<Event>::with_user_event().build().unwrap();
    let events = loop_.create_proxy();
    let requests = loader(events.clone());
    let initial = initial_volume();
    let mut player = Player::new().unwrap();
    player.set_volume(initial);
    let mut app = App {
        events,
        requests,
        generation: 0,
        screen: None,
        player,
        initial,
        view: View::new(Layout::Mini),
        mods: ModifiersState::default(),
        mouse: (0., 0.),
        drops: vec![],
        notice_until: None,
        probing: false,
        next_frame: Instant::now(),
        last_track: 0,
    };
    if !paths.is_empty() {
        app.load(intent, Selection::Files(paths));
    }
    loop_.run_app(&mut app).unwrap();
}
