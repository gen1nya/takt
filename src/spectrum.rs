//! Spectrum mapping from stream-overlay/native/fft and src/utils.js.
//! The decoder thread owns the FFT. The UI sees only timed, reduced frames.
#[cfg(not(windows))]
use gst::{ClockTime, prelude::*};
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{Arc, Mutex},
};

pub const BARS: usize = 48;
pub const INTERVAL_MS: u64 = 16;
const N: usize = 4096;
const HOP: usize = 256;
const BANDS: usize = 256;
const FLOOR: f64 = -80.;
const GAIN: f64 = 2.45f32 as f64;
const TILT: f64 = 0.42f32 as f64;
const MAX_PENDING: usize = 512;

type Levels = [f32; BARS];
type Queue = Arc<Mutex<VecDeque<(u64, Levels)>>>;

// fft_bands.cpp: these centers are neither a logarithmic nor a linear grid.
const CENTERS: [u32; BANDS] = [
    20, 31, 37, 42, 48, 53, 58, 63, 68, 73, 79, 84, 89, 95, 101, 107, 113, 119, 125, 132, 138, 145,
    152, 159, 166, 174, 182, 189, 197, 205, 214, 222, 231, 240, 249, 259, 268, 278, 288, 298, 308,
    319, 330, 341, 353, 364, 376, 388, 401, 413, 426, 439, 453, 466, 480, 495, 509, 524, 539, 555,
    570, 587, 603, 620, 637, 654, 672, 690, 708, 727, 746, 766, 785, 806, 826, 847, 869, 890, 912,
    935, 958, 981, 1005, 1029, 1054, 1079, 1105, 1131, 1157, 1184, 1211, 1239, 1268, 1296, 1326,
    1356, 1386, 1417, 1448, 1480, 1513, 1546, 1579, 1613, 1648, 1683, 1719, 1755, 1792, 1830, 1868,
    1907, 1946, 1986, 2027, 2069, 2111, 2153, 2197, 2241, 2286, 2331, 2377, 2424, 2472, 2520, 2569,
    2619, 2670, 2721, 2774, 2827, 2880, 2935, 2991, 3047, 3104, 3162, 3221, 3281, 3341, 3403, 3465,
    3529, 3593, 3658, 3724, 3791, 3860, 3929, 3999, 4070, 4142, 4215, 4289, 4365, 4441, 4519, 4597,
    4677, 4758, 4839, 4923, 5007, 5092, 5179, 5267, 5356, 5446, 5537, 5630, 5724, 5820, 5916, 6014,
    6113, 6214, 6316, 6419, 6524, 6630, 6738, 6847, 6957, 7069, 7183, 7298, 7414, 7532, 7652, 7773,
    7896, 8020, 8146, 8274, 8403, 8534, 8667, 8802, 8938, 9076, 9215, 9357, 9500, 9645, 9792, 9941,
    10092, 10244, 10399, 10556, 10714, 10875, 11037, 11202, 11369, 11537, 11708, 11881, 12056,
    12234, 12413, 12595, 12779, 12965, 13153, 13344, 13537, 13733, 13931, 14131, 14334, 14539,
    14747, 14957, 15170, 15385, 15603, 15824, 16047, 16273, 16501, 16732, 16966, 17203, 17443,
    17685, 17931, 18179, 18430, 18684, 18941, 19201, 19464, 19731, 20000,
];

fn bin_map(rate: u32) -> [Range<usize>; BANDS] {
    let width = rate as f64 / N as f64;
    let edge = |i: usize| ((CENTERS[i - 1] * CENTERS[i]) as f64).sqrt();
    std::array::from_fn(|i| {
        let low = if i == 0 { 0. } else { edge(i) };
        let high = if i + 1 == BANDS {
            rate as f64 / 2. - 1.
        } else {
            edge(i + 1)
        };
        let start = ((low / width).floor() as usize).min(N / 2);
        let end = ((high / width).ceil() as usize).min(N / 2).max(start + 1);
        start..end
    })
}

fn bar_range(i: usize) -> Range<usize> {
    let edge = |n: usize| (BANDS as f64 * (n as f64 / BARS as f64).powf(0.8)) as usize;
    edge(i)..edge(i + 1)
}

struct Analyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    output: Vec<Complex32>,
    scratch: Vec<Complex32>,
    window: [f32; N],
    bands: [Range<usize>; BANDS],
    gain: [f64; BANDS],
    groups: [Range<usize>; BARS],
    // Samples may arrive in chunks of any size. Keep the unfinished hop.
    ring: [f32; N],
    written: usize,
}

impl Analyzer {
    fn new(rate: u32) -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(N);
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            window: std::array::from_fn(|i| {
                (0.54f32 as f64
                    - 0.46f32 as f64 * (std::f64::consts::TAU * i as f64 / (N - 1) as f64).cos())
                    as f32
            }),
            bands: bin_map(rate),
            gain: std::array::from_fn(|i| {
                ((i + 10) as f64 / (BANDS + 10) as f64).powf(TILT) * GAIN
            }),
            groups: std::array::from_fn(bar_range),
            ring: [0.; N],
            written: 0,
        }
    }

    fn push(&mut self, sample: f32) -> Option<Levels> {
        self.ring[self.written % N] = sample;
        self.written += 1;
        if self.written < N || !self.written.is_multiple_of(HOP) {
            return None;
        }
        Some(self.transform())
    }

    fn transform(&mut self) -> Levels {
        for (i, sample) in self.input.iter_mut().enumerate() {
            *sample = self.ring[(self.written + i) % N] * self.window[i];
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("buffers match the FFT plan");

        // Mean linear amplitude FIRST, then dB, tilt, gain and byte quantization.
        let raw: [u8; BANDS] = std::array::from_fn(|i| {
            let bins = &self.output[self.bands[i].clone()];
            let sum: f64 = bins
                .iter()
                .map(|z| ((z.re as f64).powi(2) + (z.im as f64).powi(2)).sqrt())
                .sum();
            let magnitude = sum * 2. / N as f64 / bins.len() as f64;
            let db = 20. * (magnitude + 1e-20).log10();
            let level = ((db.max(FLOOR) - FLOOR) / -FLOOR * self.gain[i]) as f32;
            (level.clamp(0., 1.) * 255.).round() as u8
        });
        // The overlay's downscaleSpectrumWeighted operates on the 256 bytes.
        std::array::from_fn(|i| {
            let mut sum = 0.;
            let mut weights = 0.;
            for j in self.groups[i].clone() {
                let w = 1. / (j + 1) as f64;
                sum += raw[j] as f64 * w;
                weights += w;
            }
            (sum / weights / 255.) as f32
        })
    }
}

#[cfg(not(windows))]
struct Tap {
    analyzer: Analyzer,
    rate: u32,
    channels: usize,
    format: Sample,
    segment: Option<gst::FormattedSegment<ClockTime>>,
    pending: Queue,
}

// Read the first channel directly. The tap must not force a round trip
// through floating point (and possibly dither) on the way to the speakers.
#[cfg(not(windows))]
#[derive(Clone, Copy)]
enum Sample {
    F32,
    F64,
    S16,
    S24,
    S24In32,
    S32,
    U8,
}

#[cfg(not(windows))]
impl Sample {
    fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::S16 => 2,
            Self::S24 => 3,
            Self::F64 => 8,
            _ => 4,
        }
    }

    fn read(self, pcm: &[u8]) -> f32 {
        match self {
            Self::F32 => f32::from_le_bytes(pcm[..4].try_into().unwrap()),
            Self::F64 => f64::from_le_bytes(pcm[..8].try_into().unwrap()) as f32,
            Self::S16 => i16::from_le_bytes([pcm[0], pcm[1]]) as f32 / 32768.,
            Self::S24 | Self::S24In32 => {
                i32::from_le_bytes([0, pcm[0], pcm[1], pcm[2]]) as f32 / 2147483648.
            }
            Self::S32 => i32::from_le_bytes(pcm[..4].try_into().unwrap()) as f32 / 2147483648.,
            Self::U8 => (pcm[0] as f32 - 128.) / 128.,
        }
    }
}

#[cfg(not(windows))]
impl Tap {
    fn event(&mut self, event: &gst::EventRef) {
        match event.view() {
            gst::EventView::Caps(e) => {
                let Some(info) = e.caps().structure(0) else {
                    return;
                };
                self.rate = info.get::<i32>("rate").unwrap_or(0).max(0) as u32;
                self.channels = info.get::<i32>("channels").unwrap_or(0).max(0) as usize;
                self.format = match info.get::<&str>("format") {
                    Ok("F32LE") => Sample::F32,
                    Ok("F64LE") => Sample::F64,
                    Ok("S16LE") => Sample::S16,
                    Ok("S24LE") => Sample::S24,
                    Ok("S24_32LE") => Sample::S24In32,
                    Ok("S32LE") => Sample::S32,
                    Ok("U8") => Sample::U8,
                    _ => {
                        self.channels = 0;
                        return;
                    }
                };
                self.analyzer.bands = bin_map(self.rate.max(1));
            }
            gst::EventView::Segment(e) => {
                self.segment = e.segment().downcast_ref::<ClockTime>().cloned();
            }
            _ => return,
        }
        self.analyzer.written = 0;
        self.pending.lock().unwrap().clear();
    }

    fn buffer(&mut self, buffer: &gst::BufferRef) {
        if self.rate == 0 || self.channels == 0 {
            return;
        }
        let Some(pts) = buffer.pts() else { return };
        let start = self
            .segment
            .as_ref()
            .and_then(|s| s.to_stream_time(pts))
            .unwrap_or(pts);
        let Ok(map) = buffer.map_readable() else {
            return;
        };
        if buffer.flags().contains(gst::BufferFlags::DISCONT) {
            self.analyzer.written = 0;
        }
        // PipeWireEngine takes the left channel. The player's tap is pre-volume
        // and keeps the source sample rate, including for 44.1 kHz files.
        for (i, frame) in map
            .chunks_exact(self.format.bytes() * self.channels)
            .enumerate()
        {
            let sample = self.format.read(frame);
            if let Some(levels) = self.analyzer.push(sample) {
                let end = start.nseconds() + (i + 1) as u64 * 1_000_000_000 / self.rate as u64;
                let center = end.saturating_sub((N / 2) as u64 * 1_000_000_000 / self.rate as u64);
                let mut queue = self.pending.lock().unwrap();
                if queue.len() == MAX_PENDING {
                    queue.pop_front();
                }
                queue.push_back((center / 1_000_000, levels));
            }
        }
    }
}

#[cfg(any(windows, test))]
pub struct Stream {
    analyzer: Analyzer,
    rate: u32,
    start_ms: u64,
    pending: Queue,
}

#[cfg(any(windows, test))]
impl Stream {
    pub fn push(&mut self, sample: f32) {
        if let Some(levels) = self.analyzer.push(sample) {
            let time =
                self.start_ms + (self.analyzer.written - N / 2) as u64 * 1000 / self.rate as u64;
            let mut queue = self.pending.lock().unwrap();
            if queue.len() == MAX_PENDING {
                queue.pop_front();
            }
            queue.push_back((time, levels));
        }
    }
}

pub struct Spectrum {
    pending: Queue,
    last_tick: Option<u64>,
    target: Levels,
    pub bars: Levels,
    pub peaks: Levels,
    peak_at: [u64; BARS],
}

impl Default for Spectrum {
    fn default() -> Self {
        Self {
            pending: Queue::default(),
            last_tick: None,
            target: [0.; BARS],
            bars: [0.; BARS],
            peaks: [0.; BARS],
            peak_at: [0; BARS],
        }
    }
}

impl Spectrum {
    #[cfg(any(windows, test))]
    pub fn stream(&mut self, rate: u32, start_ms: u64) -> Stream {
        self.reset();
        self.pending = Queue::default();
        Stream {
            analyzer: Analyzer::new(rate),
            rate,
            start_ms,
            pending: self.pending.clone(),
        }
    }

    #[cfg(not(windows))]
    pub fn filter(&self) -> Result<gst::Element, gst::glib::BoolError> {
        let caps = gst::Caps::builder("audio/x-raw")
            .field(
                "format",
                gst::List::new([
                    "F32LE", "S16LE", "S24LE", "S24_32LE", "S32LE", "F64LE", "U8",
                ]),
            )
            .field("layout", "interleaved")
            .build();
        let filter = gst::ElementFactory::make("capsfilter")
            .property("caps", caps)
            .build()?;
        let pad = filter.static_pad("sink").unwrap();
        let tap = Mutex::new(Tap {
            analyzer: Analyzer::new(48000),
            rate: 0,
            channels: 0,
            format: Sample::F32,
            segment: None,
            pending: self.pending.clone(),
        });
        pad.add_probe(
            gst::PadProbeType::EVENT_DOWNSTREAM | gst::PadProbeType::BUFFER,
            move |_, info| {
                let mut tap = tap.lock().unwrap();
                if let Some(event) = info.event() {
                    tap.event(event)
                }
                if let Some(buffer) = info.buffer() {
                    tap.buffer(buffer)
                }
                gst::PadProbeReturn::Ok
            },
        );
        Ok(filter)
    }

    pub fn reset(&mut self) {
        self.bars.fill(0.);
        self.target.fill(0.);
        self.peaks.fill(0.);
        self.peak_at.fill(0);
        self.last_tick = None;
        // The pad clears its pending frames on each new segment. Clearing
        // them here could discard an already decoded post-seek buffer.
    }

    pub fn advance(&mut self, now: u64) {
        let mut last = self
            .last_tick
            .replace(now)
            .unwrap_or(now.saturating_sub(16));
        let dt = now.saturating_sub(last) as f32;
        {
            let mut queue = self.pending.lock().unwrap();
            while queue.front().is_some_and(|(t, _)| *t <= now) {
                let (t, levels) = queue.pop_front().unwrap();
                approach(&mut self.bars, &self.target, t.saturating_sub(last));
                self.target = levels;
                last = last.max(t);
            }
        }
        approach(&mut self.bars, &self.target, now.saturating_sub(last));
        for i in 0..BARS {
            let v = self.bars[i];
            if v >= self.peaks[i] {
                self.peaks[i] = v;
                self.peak_at[i] = now;
            } else {
                // FFTBars: 10 ms hold, then a quadratic fall, normalized to 60 Hz.
                let r = (now.saturating_sub(self.peak_at[i] + 10) as f32 / 800.).min(1.);
                let fall = 1. - (1. - r * r).powf(dt * 0.06);
                self.peaks[i] -= (self.peaks[i] - v) * fall;
            }
        }
    }
}

fn approach(bars: &mut Levels, target: &Levels, delta_ms: u64) {
    let t = (delta_ms as f32 / 16.).min(1.);
    for (bar, value) in bars.iter_mut().zip(target) {
        *bar += (value - *bar) * t;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_signal(rate: u32) -> Vec<Levels> {
        let mut analyzer = Analyzer::new(rate);
        let mut seed = 31u32;
        (0..8192)
            .filter_map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let noise = ((seed >> 8) as f32 / 8388608. - 1.) * 0.045;
                let phase = std::f64::consts::TAU * i as f64 / rate as f64;
                let tone = 0.18 * (phase * 83.).sin()
                    + 0.22 * (phase * 442.).sin()
                    + 0.11 * (phase * 3520.).sin()
                    + if i < 4800 {
                        0.04 * (phase * 6790.).sin()
                    } else {
                        0.
                    };
                analyzer.push(noise + tone as f32)
            })
            .collect()
    }

    #[test]
    fn matches_overlay_pipewire_engine_and_weighted_reduction() {
        // First complete frame from the C++ test double (the triple buffer
        // publishes an initial empty frame), reduced in the overlay's JS.
        let expected: Levels = [
            0.13044, 0.44039, 0.12129, 0.20574, 0.20741, 0.26377, 0.58761, 0.28247, 0.27786,
            0.28344, 0.22591, 0.27174, 0.25592, 0.24042, 0.24636, 0.27643, 0.26270, 0.27855,
            0.26049, 0.32158, 0.33066, 0.25363, 0.32249, 0.46925, 0.31363, 0.27608, 0.34360,
            0.29939, 0.36068, 0.36667, 0.33970, 0.57752, 0.33840, 0.38338, 0.37445, 0.37182,
            0.38426, 0.37863, 0.39906, 0.36940, 0.35201, 0.37638, 0.35473, 0.38619, 0.40313,
            0.38148, 0.41270, 0.40316,
        ];
        let frames = reference_signal(48000);
        assert_eq!(frames.len(), 17);
        for (got, want) in frames[0].iter().zip(expected) {
            assert!((got - want).abs() < 0.0001, "{got} vs {want}");
        }
    }

    #[test]
    #[cfg(not(windows))]
    fn sample_formats_agree_on_negative_half_scale() {
        for (format, bytes) in [
            (Sample::U8, vec![64]),
            (Sample::S16, vec![0, 192]),
            (Sample::S24, vec![0, 0, 192]),
            (Sample::S24In32, vec![0, 0, 192, 255]),
            (Sample::S32, vec![0, 0, 0, 192]),
            (Sample::F32, (-0.5f32).to_le_bytes().to_vec()),
            (Sample::F64, (-0.5f64).to_le_bytes().to_vec()),
        ] {
            assert_eq!(format.bytes(), bytes.len());
            assert_eq!(format.read(&bytes), -0.5);
        }
    }

    #[test]
    fn silence_and_partial_hops() {
        for rate in [8000, 44100, 96000, 192000] {
            let mut a = Analyzer::new(rate);
            for _ in 1..N {
                assert!(a.push(0.).is_none());
            }
            assert_eq!(a.push(0.).unwrap(), [0.; BARS]);
            for _ in 1..HOP {
                assert!(a.push(0.).is_none());
            }
            assert_eq!(a.push(0.).unwrap(), [0.; BARS]);
        }
    }

    #[test]
    fn frames_wait_for_playback_and_peaks_fall_separately() {
        let mut s = Spectrum::default();
        s.pending
            .lock()
            .unwrap()
            .extend([(50, [1.; BARS]), (70, [0.; BARS])]);
        s.advance(40);
        assert_eq!(s.bars[0], 0.);
        s.advance(50);
        s.advance(66);
        assert_eq!(s.peaks[0], 1.);
        s.advance(72);
        assert!(s.bars[0] < s.peaks[0]);
        assert_eq!(s.peaks[0], 1.);
        s.advance(1000);
        assert_eq!(s.peaks[0], 0.);
    }
}
