//! Symphonia decodes a bounded number of packets ahead on a worker.
//! The WASAPI callback only consumes PCM. It never waits on files, tags or FFT.
use super::{ImageSurface, Player, Track};
use crate::spectrum::Stream;
use lofty::{
    prelude::{Accessor, AudioFile, TaggedFileExt},
    probe::Probe,
};
use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source};
use std::{
    fs::File,
    path::Path,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, TryRecvError},
    },
    time::Duration,
};
use symphonia::core::{
    codecs::{audio::AudioDecoder, registry::CodecRegistry},
    errors::Error,
    formats::{FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::MediaSourceStream,
    units::Time,
};

static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    registry.register_audio_decoder::<symphonia_adapter_opus_rs::OpusAdapter>();
    registry
});

struct Decoder {
    reader: Box<dyn FormatReader>,
    codec: Box<dyn AudioDecoder>,
    id: u32,
    duration: u64,
    rate: u32,
    channels: u16,
    skip: u64,
}

impl Decoder {
    fn open(path: &Path, start: u64) -> Option<(Self, Vec<f32>)> {
        let src = File::open(path).ok()?;
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
            hint.with_extension(ext);
        }
        let mut reader = symphonia::default::get_probe()
            .probe(
                &hint,
                MediaSourceStream::new(Box::new(src), Default::default()),
                Default::default(),
                Default::default(),
            )
            .ok()?;
        let track = reader.default_track(TrackType::Audio)?;
        let params = track.codec_params.as_ref()?.audio()?;
        let codec = CODECS
            .make_audio_decoder(params, &Default::default())
            .ok()?;
        let id = track.id;
        let base = track.time_base;
        let duration = track
            .duration
            .zip(base)
            .and_then(|(d, b)| b.calc_duration(d))
            .map(|t| t.as_millis() as u64)
            .unwrap_or_default();
        let delta = if start > 0 {
            let at = reader
                .seek(
                    SeekMode::Accurate,
                    SeekTo::Time {
                        time: Time::from_millis_u64(start),
                        track_id: Some(id),
                    },
                )
                .ok()?;
            let base = base?;
            (base.calc_time(at.required_ts)?.as_nanos() - base.calc_time(at.actual_ts)?.as_nanos())
                .max(0) as u64
        } else {
            0
        };
        let mut decoder = Self {
            reader,
            codec,
            id,
            duration,
            rate: 0,
            channels: 0,
            skip: delta,
        };
        let pcm = decoder.packet()?;
        Some((decoder, pcm))
    }

    fn packet(&mut self) -> Option<Vec<f32>> {
        loop {
            let packet = self.reader.next_packet().ok()??;
            if packet.track_id != self.id {
                continue;
            }
            let buf = match self.codec.decode(&packet) {
                Ok(buf) => buf,
                Err(Error::DecodeError(_)) => continue,
                Err(_) => return None,
            };
            let rate = buf.spec().rate();
            let channels = u16::try_from(buf.spec().channels().count()).ok()?;
            if rate == 0 || channels == 0 {
                return None;
            }
            if self.rate == 0 {
                self.rate = rate;
                self.channels = channels;
                self.skip = self.skip.saturating_mul(rate as u64) / 1_000_000_000;
            }
            if self.rate != rate || self.channels != channels {
                return None;
            }
            let mut pcm = Vec::<f32>::new();
            buf.copy_to_vec_interleaved(&mut pcm);
            let frames = (pcm.len() / channels as usize) as u64;
            if frames <= self.skip {
                self.skip -= frames;
                continue;
            }
            if self.skip > 0 {
                pcm.drain(..self.skip as usize * channels as usize);
                self.skip = 0;
            }
            return Some(pcm);
        }
    }

    fn stream(mut self, first: Vec<f32>, mut fft: Stream, played: Arc<AtomicU64>) -> Pcm {
        let (tx, rx) = mpsc::sync_channel(5);
        let channels = ChannelCount::new(self.channels).unwrap();
        let rate = SampleRate::new(self.rate).unwrap();
        std::thread::spawn(move || {
            let mut next = Some(first);
            while let Some(pcm) = next {
                for &sample in pcm.iter().step_by(channels.get() as usize) {
                    fft.push(sample);
                }
                if tx.send(pcm).is_err() {
                    break;
                }
                next = self.packet();
            }
        });
        Pcm {
            channels,
            rate,
            rx,
            played,
            data: Vec::new().into_iter(),
            silence: 0,
        }
    }
}

struct Pcm {
    channels: ChannelCount,
    rate: SampleRate,
    rx: mpsc::Receiver<Vec<f32>>,
    data: std::vec::IntoIter<f32>,
    played: Arc<AtomicU64>,
    silence: u16,
}

impl Iterator for Pcm {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0.);
        }
        if self.data.len() == 0 {
            match self.rx.try_recv() {
                Ok(data) => self.data = data.into_iter(),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {
                    self.silence = self.channels.get() - 1;
                    return Some(0.);
                }
            }
        }
        let sample = self.data.next()?;
        self.played.fetch_add(1, Ordering::Relaxed);
        Some(sample)
    }
}
impl Source for Pcm {
    fn channels(&self) -> ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.rate
    }
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn metadata(track: &mut Track) -> Option<u64> {
    let file = Probe::open(&track.path).ok()?.read().ok()?;
    track.bitrate = file.properties().audio_bitrate().unwrap_or_default();
    if let Some(tags) = file.primary_tag().or_else(|| file.first_tag()) {
        for (out, value) in [
            (&mut track.title, tags.title()),
            (&mut track.artist, tags.artist()),
            (&mut track.album, tags.album()),
        ] {
            if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
                *out = value.into_owned();
            }
        }
        if let Some(art) = tags.pictures().first()
            && art.data().len() <= 16 * 1024 * 1024
            && let Ok(image) = image::load_from_memory(art.data())
        {
            let img = image.thumbnail(512, 512).into_rgba8();
            track.cover = ImageSurface::from_rgba(&img);
        }
    }
    Some(file.properties().duration().as_millis() as u64)
}

#[derive(Default)]
pub(super) struct Output {
    sink: Option<rodio::Player>,
    device: Option<MixerDeviceSink>,
    start: u64,
    played: Arc<AtomicU64>,
}
impl Output {
    pub(super) fn stop(&mut self) {
        self.sink.take();
    }
    pub(super) fn volume(&self, v: f32) {
        if let Some(s) = &self.sink {
            s.set_volume(v);
        }
    }
}

impl Player {
    fn start(&mut self, ms: u64, play: bool) -> Result<(), &'static str> {
        let track = self.track.as_mut().ok_or("Нет трека")?;
        let (decoder, first) =
            Decoder::open(&track.path, ms).ok_or("Не удалось декодировать файл")?;
        if self.audio.device.is_none() {
            self.audio.device = DeviceSinkBuilder::open_default_sink().ok();
            if let Some(device) = self.audio.device.as_mut() {
                device.log_on_drop(false);
            }
        }
        let device = self.audio.device.as_ref().ok_or("Аудиовыход недоступен")?;
        if track.rate == 0 {
            self.duration = decoder.duration;
            let fallback = metadata(track);
            if self.duration == 0 {
                self.duration = fallback.unwrap_or_default();
            }
            track.rate = decoder.rate;
            track.channels = decoder.channels.into();
        }
        let sink = rodio::Player::connect_new(device.mixer());
        if !play {
            sink.pause();
        }
        sink.set_volume(if self.muted {
            0.
        } else {
            self.volume.powi(3) as f32
        });
        let fft = self.spectrum.stream(track.rate, ms);
        self.audio.played = Arc::default();
        self.audio.start = ms;
        self.audio.stop();
        sink.append(decoder.stream(first, fft, self.audio.played.clone()));
        self.audio.sink = Some(sink);
        self.playing = play;
        self.elapsed = ms;
        self.ended = false;
        Ok(())
    }

    pub fn set_playing(&mut self, play: bool) {
        if self.track.is_none() {
            return;
        }
        if self.ended || self.audio.sink.is_none() {
            if play && let Err(reason) = self.start(0, true) {
                self.fail(reason);
            }
        } else if let Some(s) = &self.audio.sink {
            if play {
                s.play();
            } else {
                s.pause();
            }
            self.playing = play;
        }
    }
    pub fn seek(&mut self, ms: u64) {
        if self.duration > 0 {
            let _ = self.start(ms.min(self.duration.saturating_sub(1)), self.playing);
        }
    }
    pub fn tick(&mut self) {
        if !self.playing {
            return;
        }
        let (Some(s), Some(t)) = (&self.audio.sink, &self.track) else {
            return;
        };
        let n = self.audio.played.load(Ordering::Relaxed);
        self.elapsed = self.audio.start + n * 1000 / (t.channels as u64 * t.rate as u64);
        self.spectrum.advance(self.elapsed);
        if s.empty() {
            self.playing = false;
            self.ended = true;
            self.elapsed = self.duration;
            self.spectrum.reset();
            if self.repeat && n > 0 {
                self.set_playing(true);
            } else {
                self.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::Intent;
    use std::time::Instant;

    // Hosted runners need no audio endpoint to exercise decoding and seeking.
    #[test]
    fn decode_and_seek_pcm() {
        let path = std::env::temp_dir().join(format!("takt-test-{}.wav", std::process::id()));
        let mut wav = b"RIFF".to_vec();
        let data_len = 48000u32 * 2;
        wav.extend((36 + data_len).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(48000u32.to_le_bytes());
        wav.extend(data_len.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(data_len.to_le_bytes());
        for i in 0..48000 {
            wav.extend(if i < 24000 { 8192i16 } else { -8192i16 }.to_le_bytes());
        }
        std::fs::write(&path, wav).unwrap();
        for (start, want) in [(0, 0.25), (600, -0.25)] {
            let (decoder, buf) = Decoder::open(&path, start).unwrap();
            assert_eq!(
                (decoder.channels, decoder.rate, decoder.duration),
                (1, 48000, 1000)
            );
            assert!((buf[0] - want).abs() < 0.001);
        }
        std::fs::remove_file(path).unwrap();
    }

    fn wait(p: &mut Player, until: impl Fn(&Player) -> bool) {
        let start = Instant::now();
        while !until(p) {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "timeout at {} ms, {:?}",
                p.elapsed,
                p.error
            );
            std::thread::sleep(Duration::from_millis(12));
            p.tick();
        }
    }

    #[test]
    #[ignore = "requires an audio endpoint and TAKT_TEST_AUDIO with at least two seconds of sound"]
    fn windows_playback() {
        let path = std::path::PathBuf::from(std::env::var_os("TAKT_TEST_AUDIO").unwrap());
        let mut p = Player::new().unwrap();
        p.set_volume(0.);
        p.submit(vec![path.clone()], Intent::Play);
        assert!(p.playing, "{:?}", p.error);
        assert!(p.duration > 2000, "duration {}", p.duration);
        wait(&mut p, |p| p.elapsed >= 240);
        assert!(p.spectrum.bars.iter().any(|b| *b > 0.1));
        p.set_playing(false);
        p.submit(vec!["Cargo.toml".into(), path.clone()], Intent::Append);
        let first = p.track_id;
        assert!(!p.playing && p.upcoming.len() == 2);
        let center = p.duration / 2;
        p.seek(center);
        assert_eq!(p.elapsed, center);
        p.set_playing(true);
        wait(&mut p, |p| p.elapsed > center + 250);
        assert!(p.spectrum.bars.iter().any(|b| *b > 0.1));
        p.repeat = true;
        p.seek(p.duration - 250);
        wait(&mut p, |p| p.elapsed < 500);
        assert_eq!(p.track_id, first);
        p.repeat = false;
        p.seek(p.duration - 250);
        wait(&mut p, |p| p.track_id > first && p.elapsed > 100);
        assert!(p.playing && p.has_previous() && p.upcoming.is_empty());
        p.seek(p.duration - 250);
        wait(&mut p, |p| p.ended);
        p.set_playing(true);
        wait(&mut p, |p| p.elapsed > 100);
        assert!(p.playing && !p.ended);
        p.submit(vec![path], Intent::Play);
        assert!(!p.multiple());
    }
}
