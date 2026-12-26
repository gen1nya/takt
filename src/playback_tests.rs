use super::*;
use crate::view::{Layout, View};
use gtk::prelude::TextureExt;
use std::time::{Duration, Instant};

fn silent_player() -> Player {
    gst::init().unwrap();
    Player::new().unwrap()
}

fn pump(player: &mut Player, until: impl Fn(&Player) -> bool) {
    let start = Instant::now();
    let bus = player.bus();
    while !until(player) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timeout at {} ms",
            player.elapsed
        );
        if let Some(message) = bus.timed_pop(ClockTime::from_mseconds(20)) {
            player.message(&message);
        }
        if player.playing {
            player.tick();
        }
    }
}

fn save(view: &mut View, player: &Player, name: &str) {
    let bounds = view.layout.window();
    let (width, height) = (bounds.2 as i32, bounds.3 as i32);
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
    {
        let c = cairo::Context::new(&surface).unwrap();
        view.draw(&c, player).unwrap();
        view.graph(&c, player).unwrap();
        view.timeline(&c, player).unwrap();
    }
    let bytes = glib::Bytes::from_owned(surface.take_data().unwrap());
    let texture = gtk::gdk::MemoryTexture::new(
        width,
        height,
        gtk::gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        width as usize * 4,
    );
    texture.save_to_png(format!("target/{name}.png")).unwrap();
}

#[test]
#[ignore = "set TAKT_TEST_AUDIO to a non-silent local audio file longer than 2 s"]
fn playback() {
    let mut p = silent_player();
    let path = std::env::var("TAKT_TEST_AUDIO").unwrap();
    let mut view = View::default();
    save(&mut view, &p, "welcome");
    let mut mini = View::new(Layout::Mini);
    save(&mut mini, &p, "welcome-mini");
    p.submit(vec![PathBuf::from(&path)], Intent::Play);
    pump(&mut p, |p| p.elapsed >= 220 || p.error.is_some());
    assert!(p.playing && p.error.is_none());
    assert!(p.duration > 2000);
    assert!(p.track.as_ref().unwrap().rate > 0);
    assert!(p.spectrum.bars.iter().any(|b| *b > 0.1));
    let track = p.track.as_ref().unwrap();
    eprintln!(
        "{} / {} / {} / picture={}",
        track.title,
        track.subtitle(),
        track.detail(),
        track.has_picture
    );
    p.set_playing(false);
    p.seek(p.duration / 3);
    p.set_playing(true);
    pump(&mut p, |p| p.elapsed >= p.duration / 3 + 250);
    assert!((p.elapsed as i64 - p.duration as i64 / 3).abs() < 700);
    assert!(
        p.spectrum.bars.iter().any(|b| *b > 0.1),
        "spectrum after seek"
    );
    save(&mut view, &p, "playback");
    save(&mut mini, &p, "playback-mini");
    let first = p.track_id;
    p.set_playing(false);
    p.submit(
        vec![PathBuf::from("Cargo.toml"), PathBuf::from(&path)],
        Intent::Append,
    );
    assert_eq!(p.track_id, first);
    assert!(!p.playing);
    p.repeat = true;
    p.seek(p.duration - 120);
    p.set_playing(true);
    pump(&mut p, |p| p.elapsed < 500);
    assert!(p.playing);
    assert_eq!(p.track_id, first);
    assert_eq!(p.upcoming.len(), 2);
    p.repeat = false;
    p.seek(p.duration - 120);
    pump(&mut p, |p| {
        p.track_id == first + 2 && p.duration > 0 && p.elapsed > 50
    });
    assert!(p.playing && p.error.is_none());
    assert!(p.has_previous() && p.upcoming.is_empty());
    p.previous();
    assert_eq!(p.upcoming.len(), 1);
    assert!(!p.has_previous());
    p.next();
    pump(&mut p, |p| p.duration > 0 && p.elapsed > 100);
    p.seek(p.duration - 120);
    pump(&mut p, |p| !p.playing);
    assert!(p.ended);
    p.set_playing(true);
    pump(&mut p, |p| p.elapsed > 50 && p.elapsed < 500);
    assert!(p.playing);
    p.submit(vec![PathBuf::from("Cargo.toml")], Intent::Play);
    pump(&mut p, |p| p.error.is_some());
    save(&mut view, &p, "error");
    p.submit(vec![PathBuf::from(&path)], Intent::Play);
    pump(&mut p, |p| p.elapsed >= 100);
    assert!(p.playing && p.error.is_none());
    assert!(!p.multiple());
}

// Silent documentation preview: feed synthetic, band-limited noise into the
// actual FFT, then render the same view that paints the compact GTK player.
#[test]
#[ignore = "renders the README animation in target/preview"]
fn preview_frames() {
    std::fs::create_dir_all("target/preview").unwrap();
    let mut p = silent_player();
    let mut track = Track::new(Path::new("Последний трамвай.flac"));
    track.title = "Last Tram".into();
    track.artist = "Night Line".into();
    track.album = "After Hours".into();
    p.track = Some(track);
    p.duration = 213000;
    p.playing = true;
    let mut view = View::new(Layout::Mini);
    let mut stream = p.spectrum.stream(48000, 0);
    let mut seed = 113u32;
    let mut low = 0f32;
    let mut mid = 0f32;
    for frame in 0..110 {
        for j in 0..1920 {
            let time = (frame * 1920 + j) as f32 / 48000.;
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = (seed >> 8) as f32 / 8388608. - 1.;
            low += 0.026 * (noise - low);
            mid += 0.33 * (noise - mid);
            let pulse = (-(time % 0.5) * 12.).exp();
            let hiss = (-((time + 0.125) % 0.25) * 24.).exp();
            let swell = (time * std::f32::consts::PI).sin() * 0.5 + 0.5;
            stream.push(
                low * (0.6 + 4.0 * pulse)
                    + mid * (0.011 + 0.18 * swell)
                    + noise * (0.001 + hiss * 0.055),
            );
        }
        let now = frame * 40;
        p.spectrum.advance(now);
        if frame >= 10 {
            p.elapsed = 76000 + now;
            save(&mut view, &p, &format!("preview/{:03}", frame - 10));
        }
    }
}
