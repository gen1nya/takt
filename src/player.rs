use crate::graphics::ImageSurface;
use crate::queue::Intent;
use crate::{art, spectrum::Spectrum};
#[cfg(not(windows))]
use gst::{ClockTime, MessageView, State, prelude::*, tags};
#[cfg(not(windows))]
use gtk::gio::prelude::FileExt;
#[cfg(windows)]
#[path = "windows/audio.rs"]
mod audio;
#[cfg(not(windows))]
use gtk::{cairo, gdk::prelude::GdkCairoContextExt, gdk_pixbuf::Pixbuf, gio, glib};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub format: String,
    pub rate: u32,
    pub channels: u32,
    pub bitrate: u32,
    pub cover: ImageSurface,
    #[cfg(not(windows))]
    has_picture: bool,
}

impl Track {
    fn new(path: &Path) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let (artist, title) = name.split_once(" - ").unwrap_or(("", &name));
        Self {
            path: path.to_owned(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            format: path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase(),
            rate: 0,
            channels: 0,
            bitrate: 0,
            cover: art::sleeve(&name),
            #[cfg(not(windows))]
            has_picture: false,
        }
    }

    #[cfg(not(windows))]
    fn tags(&mut self, list: &gst::TagListRef) -> bool {
        let mut changed = false;
        for (field, tag) in [
            (&mut self.title, list.get::<tags::Title>()),
            (&mut self.artist, list.get::<tags::Artist>()),
            (&mut self.album, list.get::<tags::Album>()),
        ] {
            if let Some(tag) = tag {
                let value = tag.get().trim();
                if !value.is_empty() && field != value {
                    *field = value.to_string();
                    changed = true;
                }
            }
        }
        // Some decoders send a new instantaneous bitrate every buffer.
        // Only show a stable rate so metadata doesn't flicker or redraw at audio cadence.
        if self.bitrate == 0
            && let Some(rate) = list
                .get::<tags::NominalBitrate>()
                .or_else(|| list.get::<tags::Bitrate>())
        {
            self.bitrate = rate.get() / 1000;
            changed = true;
        }
        if !self.has_picture
            && let Some(sample) = list
                .get::<tags::Image>()
                .or_else(|| list.get::<tags::PreviewImage>())
            && let Some(image) = cover_art(&sample.get())
        {
            self.has_picture = true;
            self.cover = image;
            changed = true;
        }
        changed
    }

    pub fn detail(&self) -> String {
        let mut parts = Vec::new();
        if self.rate > 0 {
            parts.push(format!("{} кГц", self.rate as f64 / 1000.));
        }
        if self.channels > 0 {
            parts.push(match self.channels {
                1 => "моно".into(),
                2 => "стерео".into(),
                n => format!("{n} кан."),
            });
        }
        if self.bitrate > 0 && !matches!(self.format.as_str(), "WAV" | "FLAC" | "AIFF") {
            parts.push(format!("{} кбит/с", self.bitrate));
        }
        parts.join("   ·   ")
    }

    pub fn subtitle(&self) -> String {
        [&self.artist, &self.album]
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("  ·  ")
    }
}

#[cfg(not(windows))]
fn cover_art(sample: &gst::Sample) -> Option<cairo::ImageSurface> {
    let buffer = sample.buffer()?;
    if buffer.size() > 16 * 1024 * 1024 {
        return None;
    }
    let bytes = glib::Bytes::from(buffer.map_readable().ok()?.as_slice());
    let stream = gio::MemoryInputStream::from_bytes(&bytes);
    let image =
        Pixbuf::from_stream_at_scale(&stream, 512, 512, true, gio::Cancellable::NONE).ok()?;
    let surface =
        cairo::ImageSurface::create(cairo::Format::ARgb32, image.width(), image.height()).ok()?;
    let context = cairo::Context::new(&surface).ok()?;
    context.set_source_pixbuf(&image, 0., 0.);
    context.paint().ok()?;
    Some(surface)
}

pub struct Player {
    #[cfg(windows)]
    audio: audio::Output,
    #[cfg(not(windows))]
    engine: gst::Element,
    #[cfg(not(windows))]
    filter: gst::Element,
    pub track: Option<Track>,
    pub upcoming: VecDeque<PathBuf>,
    history: Vec<PathBuf>,
    pub playing: bool,
    pub repeat: bool,
    pub volume: f64,
    pub muted: bool,
    pub elapsed: u64,
    pub duration: u64,
    pub spectrum: Spectrum,
    pub error: Option<String>,
    pub ended: bool,
    pub track_id: u64,
    #[cfg(not(windows))]
    pub seek_id: u64,
}

impl Player {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let spectrum = Spectrum::default();
        #[cfg(not(windows))]
        let filter = spectrum.filter()?;
        #[cfg(not(windows))]
        let engine = gst::ElementFactory::make("playbin3")
            .property_from_str("flags", "audio+soft-volume")
            .property("audio-filter", &filter)
            .build()?;
        #[cfg(all(test, not(windows)))]
        {
            let output = gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()?;
            engine.set_property("audio-sink", output);
        }
        let mut player = Self {
            #[cfg(windows)]
            audio: audio::Output::default(),
            #[cfg(not(windows))]
            engine,
            #[cfg(not(windows))]
            filter,
            track: None,
            upcoming: VecDeque::new(),
            history: vec![],
            playing: false,
            repeat: false,
            volume: 0.,
            muted: false,
            elapsed: 0,
            duration: 0,
            spectrum,
            error: None,
            ended: false,
            track_id: 0,
            #[cfg(not(windows))]
            seek_id: 0,
        };
        player.set_volume(0.75);
        Ok(player)
    }

    pub fn submit(&mut self, paths: Vec<PathBuf>, intent: Intent) {
        if paths.is_empty() {
            return;
        }
        if intent == Intent::Play {
            self.stop();
        }
        self.upcoming.extend(paths);
        if self.track.is_none() || self.ended {
            self.next();
        }
    }

    pub fn has_previous(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn multiple(&self) -> bool {
        self.has_previous() || !self.upcoming.is_empty()
    }

    pub fn previous(&mut self) {
        if let Some(previous) = self.history.pop() {
            if let Some(current) = self.track.take() {
                self.upcoming.push_front(current.path);
            }
            self.upcoming.push_front(previous);
            self.next();
        } else {
            self.seek(0);
        }
    }

    pub fn next(&mut self) {
        self.jump(0);
    }

    pub fn jump(&mut self, index: usize) {
        if index >= self.upcoming.len() {
            return;
        }
        if let Some(t) = self.track.take() {
            self.history.push(t.path);
        }
        self.history.extend(self.upcoming.drain(..index));
        self.reset_stream();
        // A file can disappear between selecting a folder and reaching it.
        while let Some(path) = self.upcoming.pop_front() {
            if !path.is_file() {
                self.error = Some("Файл недоступен".into());
                continue;
            }
            #[cfg(not(windows))]
            self.engine
                .set_property("uri", gio::File::for_path(&path).uri());
            self.track_id += 1;
            self.track = Some(Track::new(&path));
            self.error = None;
            self.set_playing(true);
            if self.playing {
                return;
            }
        }
        self.history.clear();
    }

    pub fn move_item(&mut self, from: usize, to: usize) {
        if from != to
            && to < self.upcoming.len()
            && let Some(item) = self.upcoming.remove(from)
        {
            self.upcoming.insert(to, item);
        }
    }

    pub fn stop(&mut self) {
        self.upcoming.clear();
        self.history.clear();
        self.error = None;
        self.reset_stream();
    }

    fn reset_stream(&mut self) {
        #[cfg(windows)]
        self.audio.stop();
        #[cfg(not(windows))]
        let _ = self.engine.set_state(State::Null);
        self.track = None;
        self.elapsed = 0;
        self.duration = 0;
        self.ended = false;
        self.playing = false;
        self.spectrum.reset();
    }

    fn fail(&mut self, reason: &str) {
        self.reset_stream();
        if self.upcoming.is_empty() {
            self.history.clear();
        }
        self.error = Some(reason.into());
    }

    #[cfg(not(windows))]
    pub fn set_playing(&mut self, playing: bool) {
        if self.track.is_none() {
            return;
        }
        if playing && self.ended {
            self.seek(0);
        }
        let state = if playing {
            State::Playing
        } else {
            State::Paused
        };
        if self.engine.set_state(state).is_err() {
            self.fail("Не удалось запустить звук");
        } else {
            self.playing = playing;
        }
    }

    #[cfg(not(windows))]
    pub fn seek(&mut self, ms: u64) {
        if self.track.is_none() {
            return;
        }
        let ms = if self.duration == 0 {
            0
        } else {
            ms.min(self.duration.saturating_sub(1))
        };
        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
        if self
            .engine
            .seek_simple(flags, ClockTime::from_mseconds(ms))
            .is_ok()
        {
            self.elapsed = ms;
            self.seek_id += 1;
            self.ended = false;
            self.spectrum.reset();
        }
    }

    pub fn offset(&mut self, ms: i64) {
        self.seek(self.elapsed.saturating_add_signed(ms));
    }

    pub fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0., 1.);
        #[cfg(not(windows))]
        self.engine.set_property("volume", self.volume.powi(3));
        self.mute(false);
    }

    pub fn mute(&mut self, muted: bool) {
        self.muted = muted;
        #[cfg(windows)]
        self.audio.volume(if muted {
            0.
        } else {
            self.volume.powi(3) as f32
        });
        #[cfg(not(windows))]
        self.engine.set_property("mute", muted);
    }

    #[cfg(not(windows))]
    pub fn bus(&self) -> gst::Bus {
        self.engine.bus().unwrap()
    }

    #[cfg(not(windows))]
    fn read_stream_info(&mut self) {
        if let Some(track) = &mut self.track
            && let Some(caps) = self
                .filter
                .static_pad("sink")
                .and_then(|pad| pad.current_caps())
            && let Some(info) = caps.structure(0)
        {
            track.rate = info.get::<i32>("rate").unwrap_or(0) as u32;
            track.channels = info.get::<i32>("channels").unwrap_or(0) as u32;
        }
        if let Some(t) = self.engine.query_duration::<ClockTime>() {
            self.duration = t.mseconds();
        }
    }

    // Bus messages are delivered on the GTK main context. No UI work runs
    // on either the decoder thread or the audio output thread.
    #[cfg(not(windows))]
    pub fn message(&mut self, message: &gst::MessageRef) -> bool {
        if self.track.is_none() {
            return false;
        }
        match message.view() {
            MessageView::Error(err) => {
                eprintln!("{} ({:?})", err.error(), err.debug());
                self.fail("Не удалось воспроизвести файл");
                self.next();
            }
            MessageView::Eos(_) => {
                self.playing = false;
                self.ended = true;
                self.elapsed = self.duration;
                self.spectrum.reset();
                if self.repeat && self.duration > 0 {
                    self.set_playing(true);
                } else if !self.upcoming.is_empty() {
                    self.next();
                } else {
                    self.set_playing(false);
                }
            }
            MessageView::Tag(tag) => return self.track.as_mut().unwrap().tags(&tag.tags()),
            MessageView::DurationChanged(_) | MessageView::AsyncDone(_) => self.read_stream_info(),
            _ => return false,
        }
        true
    }

    #[cfg(not(windows))]
    pub fn tick(&mut self) {
        if let Some(pos) = self.engine.query_position::<ClockTime>() {
            self.elapsed = pos.mseconds();
        }
        self.spectrum.advance(self.elapsed);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop()
    }
}

#[cfg(all(test, not(windows)))]
#[path = "playback_tests.rs"]
mod tests;
