//! A clean-room MilkDrop-style music visualizer, rendered headless on the CPU.
//!
//! This is the Vector Player engine, ported from WebGL to plain Rust so a bot on a server can show it
//! as a camera in a voice call. It is not `.milk` preset playback: it reimplements the pipeline
//! MilkDrop made famous, from first principles.
//!
//! 1. **Feedback warp**: the previous frame is re-sampled through a displaced field (zoom, rotation,
//!    a sine ripple) and faded toward black, so trails smear, swirl and die away.
//! 2. **Additive geometry**: an oscilloscope waveform and an audio-driven shape (ring, spiral,
//!    polygon or star) glow on top.
//! 3. **Presets**: switching morphs every parameter to the new values over 1.5 s.
//!
//! ```
//! let mut viz = vector_milkdrop::Visualizer::new(320, 180);
//! let tone: Vec<i16> = (0..4800).map(|i| ((i as f32 * 0.06).sin() * 8000.0) as i16).collect();
//! viz.push_audio(&tone, 1);                // 48 kHz PCM, mono or interleaved stereo
//! let rgba = viz.render(1.0 / 30.0);       // one frame, width * height * 4 bytes
//! assert_eq!(rgba.len(), 320 * 180 * 4);
//! viz.next_preset();
//! ```
//!
//! With the `sdk` feature, [`sdk::Live`] shares it into a Vector voice call as the bot's camera.

mod analyser;
mod presets;
#[cfg(feature = "sdk")]
pub mod sdk;

pub use analyser::FFT_SIZE;
pub use presets::{Preset, Shape, PRESETS};

use analyser::Analyser;
use std::collections::VecDeque;

/// The sample rate audio is expected at (Vector calls run at 48 kHz).
pub const SAMPLE_RATE: u32 = 48_000;
const BLEND_SECONDS: f32 = 1.5;

/// The audio bands of the current frame, about 0..1 (up to 1.5 when loud).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bands {
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub energy: f32,
}

pub struct Visualizer {
    w: usize,
    h: usize,
    /// Two RGB8 frames, rows bottom-up as in GL; `cur` is written this frame.
    frames: [Vec<[u8; 3]>; 2],
    cur: usize,
    out: Vec<u8>,
    analyser: Analyser,
    recent: VecDeque<f32>,
    window: Vec<f32>,
    freq: Vec<u8>,
    wave: Vec<u8>,
    bands: Bands,
    time: f32,
    rot: f32,
    preset: usize,
    from: Preset,
    to: Preset,
    params: Preset,
    blend_t: f32,
    frame_count: u64,
}

impl Visualizer {
    /// A visualizer drawing `width` x `height` pictures (at least 2 x 2).
    pub fn new(width: u32, height: u32) -> Self {
        let (w, h) = (width.max(2) as usize, height.max(2) as usize);
        let p = PRESETS[0];
        Visualizer {
            w,
            h,
            frames: [vec![[0; 3]; w * h], vec![[0; 3]; w * h]],
            cur: 0,
            out: vec![0; w * h * 4],
            analyser: Analyser::default(),
            recent: VecDeque::from(vec![0.0; FFT_SIZE]),
            window: vec![0.0; FFT_SIZE],
            freq: vec![0; 256],
            wave: vec![128; FFT_SIZE],
            bands: Bands::default(),
            time: 0.0,
            rot: 0.0,
            preset: 0,
            from: p,
            to: p,
            params: p,
            blend_t: 1.0,
            frame_count: 0,
        }
    }

    pub fn width(&self) -> u32 {
        self.w as u32
    }
    pub fn height(&self) -> u32 {
        self.h as u32
    }
    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }
    pub fn bands(&self) -> Bands {
        self.bands
    }

    /// Hand over the audio being heard, 48 kHz signed 16-bit, `channels` 1 or 2 (interleaved).
    /// Only the latest [`FFT_SIZE`] samples matter for the next frame.
    pub fn push_audio(&mut self, pcm: &[i16], channels: u16) {
        let ch = channels.max(1) as usize;
        let frames = pcm.len() / ch;
        let skip = frames.saturating_sub(FFT_SIZE);
        for f in skip..frames {
            let s = (0..ch).map(|c| pcm[f * ch + c] as f32).sum::<f32>() / (ch as f32 * 32768.0);
            self.recent.pop_front();
            self.recent.push_back(s);
        }
    }

    /// Silence: what's heard stops (paused, between songs).
    pub fn clear_audio(&mut self) {
        for s in self.recent.iter_mut() {
            *s = 0.0;
        }
    }

    pub fn preset_names() -> Vec<&'static str> {
        PRESETS.iter().map(|p| p.name).collect()
    }
    pub fn preset(&self) -> usize {
        self.preset
    }
    pub fn preset_name(&self) -> &'static str {
        PRESETS[self.preset].name
    }

    /// Morph to preset `index` (wraps around) over 1.5 s.
    pub fn set_preset(&mut self, index: i64) {
        let n = PRESETS.len() as i64;
        self.preset = index.rem_euclid(n) as usize;
        self.from = self.params;
        self.to = PRESETS[self.preset];
        self.blend_t = 0.0;
    }
    /// Morph to the preset named `name` (case-insensitive). False if there's none.
    pub fn set_preset_by_name(&mut self, name: &str) -> bool {
        match PRESETS.iter().position(|p| p.name.eq_ignore_ascii_case(name.trim())) {
            Some(i) => {
                self.set_preset(i as i64);
                true
            }
            None => false,
        }
    }
    pub fn next_preset(&mut self) {
        self.set_preset(self.preset as i64 + 1);
    }
    pub fn prev_preset(&mut self) {
        self.set_preset(self.preset as i64 - 1);
    }

    /// Advance `dt` seconds and draw a frame. RGBA, rows top to bottom, `width * height * 4` bytes.
    pub fn render(&mut self, dt: f32) -> &[u8] {
        let dt = dt.clamp(0.0, 0.05);
        self.time += dt;
        self.read_audio();
        if self.blend_t < 1.0 {
            self.blend_t = (self.blend_t + dt / BLEND_SECONDS).min(1.0);
            let t = self.blend_t.clamp(0.0, 1.0);
            self.params = presets::blend(&self.from, &self.to, t * t * (3.0 - 2.0 * t));
        }
        self.rot += self.params.rot_speed * dt;
        self.warp();
        self.geometry();
        self.blit();
        self.cur = 1 - self.cur;
        self.frame_count += 1;
        &self.out
    }

    fn read_audio(&mut self) {
        for (d, s) in self.window.iter_mut().zip(self.recent.iter()) {
            *d = *s;
        }
        self.analyser.analyse(&self.window, &mut self.freq, &mut self.wave);
        let f = &self.freq;
        let sum = |a: usize, b: usize| f[a..b].iter().map(|v| *v as f32).sum::<f32>();
        let bass = (sum(0, 12) / (12.0 * 255.0)).clamp(0.0, 1.5);
        let mid = (sum(12, 65) / (53.0 * 255.0)).clamp(0.0, 1.5);
        let treble = (sum(65, 180) / (115.0 * 255.0)).clamp(0.0, 1.5);
        self.bands = Bands { bass, mid, treble, energy: bass * 0.5 + mid * 0.35 + treble * 0.15 };
    }

    /// Previous frame -> current, through the displaced field, faded by decay.
    fn warp(&mut self) {
        let p = self.params;
        let (w, h) = (self.w, self.h);
        let aspect = w as f32 / h as f32;
        let zoom = p.zoom + self.bands.bass * p.bass_zoom;
        let (c, s) = (self.rot.cos(), self.rot.sin());
        let (amp, freq, time, decay) = (p.warp_amp, p.warp_freq, self.time, p.decay);
        let (prev, cur) = if self.cur == 0 {
            let (a, b) = self.frames.split_at_mut(1);
            (&b[0], &mut a[0])
        } else {
            let (a, b) = self.frames.split_at_mut(1);
            (&a[0], &mut b[0])
        };
        for y in 0..h {
            let v = (y as f32 + 0.5) / h as f32;
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let mut px = (u - 0.5) * aspect;
                let py = v - 0.5;
                // mat2(c, -s, s, c) * p (GLSL is column-major)
                let rx = c * px + s * py;
                let ry = -s * px + c * py;
                px = rx / zoom / aspect + 0.5;
                let mut qy = ry / zoom + 0.5;
                let qx = px + amp * (qy * freq + time * 0.7).sin();
                qy += amp * (qx * freq - time * 0.5).cos();
                let col = sample(prev, w, h, qx, qy);
                cur[y * w + x] = [
                    (col[0] * decay).round() as u8,
                    (col[1] * decay).round() as u8,
                    (col[2] * decay).round() as u8,
                ];
            }
        }
    }

    /// The waveform and the shape, as 2-pixel lines added on top.
    fn geometry(&mut self) {
        let p = self.params;
        let b = self.bands;
        let aspect = self.w as f32 / self.h as f32;
        let hue = (p.hue_base + self.time * p.hue_speed).rem_euclid(360.0);
        let mut lines: Vec<(Vec<(f32, f32)>, [f32; 3])> = Vec::new();

        let n = 256;
        let amp = 0.45 * (0.7 + 0.6 * b.energy.min(1.0));
        let wave: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                let s = self.wave[(i * self.wave.len()) / n] as f32;
                (-1.0 + 2.0 * i as f32 / (n - 1) as f32, (s - 128.0) / 128.0 * amp)
            })
            .collect();
        lines.push((wave, hsl(hue + p.wave_color, 1.0, 0.55 + 0.25 * b.energy.min(1.0))));

        let rot = self.rot;
        let tau = std::f32::consts::TAU;
        let mut pts = Vec::new();
        let mut at = |th: f32, r: f32| pts.push((th.cos() * r / aspect, th.sin() * r));
        match p.shape {
            Shape::Ring => {
                let (segs, base) = (64, 0.22 + 0.30 * b.bass);
                for k in 0..=segs {
                    let bin = self.freq[(k * 100) / segs] as f32 / 255.0;
                    at(k as f32 / segs as f32 * tau + rot, base * (1.0 + 0.6 * bin));
                }
            }
            Shape::Spiral => {
                let (turns, steps) = (4.0, 120);
                for k in 0..=steps {
                    let f = k as f32 / steps as f32;
                    at(f * turns * tau + rot, 0.04 + 0.34 * f * (1.0 + 0.5 * b.bass));
                }
            }
            Shape::Polygon => {
                let sides = 5 + (b.mid * 3.0).floor() as usize;
                let r = 0.30 + 0.25 * b.bass;
                for k in 0..=sides {
                    at(k as f32 / sides as f32 * tau + rot, r);
                }
            }
            Shape::Star => {
                let spikes = 5;
                for k in 0..=spikes * 2 {
                    let r = if k % 2 == 0 { 0.34 + 0.30 * b.bass } else { 0.14 + 0.16 * b.treble };
                    at(k as f32 / (spikes * 2) as f32 * tau + rot, r);
                }
            }
        }
        lines.push((pts, hsl(hue + p.shape_color, 1.0, 0.6)));

        let cur = self.cur;
        for (pts, color) in lines {
            self.polyline(cur, &pts, 2.0, color);
        }
    }

    /// A thick polyline as two triangles a segment, in clip space, added to the frame.
    fn polyline(&mut self, target: usize, pts: &[(f32, f32)], width_px: f32, color: [f32; 3]) {
        let (wx, wy) = (width_px / self.w as f32 * 2.0, width_px / self.h as f32 * 2.0);
        let add = [(color[0] * 255.0).round() as u16, (color[1] * 255.0).round() as u16, (color[2] * 255.0).round() as u16];
        for seg in pts.windows(2) {
            let ((x0, y0), (x1, y1)) = (seg[0], seg[1]);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let len = (dx * dx + dy * dy).sqrt();
            let len = if len == 0.0 { 1.0 } else { len };
            let (ox, oy) = (-dy / len * wx / 2.0, dx / len * wy / 2.0);
            let a = (x0 - ox, y0 - oy);
            let b = (x0 + ox, y0 + oy);
            let c = (x1 - ox, y1 - oy);
            let d = (x1 + ox, y1 + oy);
            self.triangle(target, a, b, c, add);
            self.triangle(target, c, d, b, add);
        }
    }

    fn triangle(&mut self, target: usize, a: (f32, f32), b: (f32, f32), c: (f32, f32), add: [u16; 3]) {
        let (w, h) = (self.w as f32, self.h as f32);
        let to_px = |p: (f32, f32)| ((p.0 + 1.0) * 0.5 * w, (p.1 + 1.0) * 0.5 * h);
        let (a, b, c) = (to_px(a), to_px(b), to_px(c));
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if area.abs() < 1e-9 {
            return;
        }
        let x0 = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
        let x1 = (a.0.max(b.0).max(c.0).ceil() as usize).min(self.w);
        let y0 = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
        let y1 = (a.1.max(b.1).max(c.1).ceil() as usize).min(self.h);
        let edge = |p: (f32, f32), q: (f32, f32), x: f32, y: f32| (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0);
        let frame = &mut self.frames[target];
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (e0, e1, e2) = (edge(a, b, px, py), edge(b, c, px, py), edge(c, a, px, py));
                let inside = if area > 0.0 { e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0 } else { e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0 };
                if inside {
                    let px = &mut frame[y * self.w + x];
                    for k in 0..3 {
                        px[k] = (px[k] as u16 + add[k]).min(255) as u8;
                    }
                }
            }
        }
    }

    /// The finished frame, flipped to top-down rows.
    fn blit(&mut self) {
        let src = &self.frames[self.cur];
        for y in 0..self.h {
            let row = self.h - 1 - y;
            for x in 0..self.w {
                let s = src[row * self.w + x];
                let o = (y * self.w + x) * 4;
                self.out[o..o + 4].copy_from_slice(&[s[0], s[1], s[2], 255]);
            }
        }
    }
}

/// Bilinear sample with clamp-to-edge, texel centres at (i + 0.5) / size.
fn sample(frame: &[[u8; 3]], w: usize, h: usize, u: f32, v: f32) -> [f32; 3] {
    let x = (u * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let y = (v * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b, c, d) = (frame[y0 * w + x0], frame[y0 * w + x1], frame[y1 * w + x0], frame[y1 * w + x1]);
    let mut out = [0.0; 3];
    for k in 0..3 {
        let top = a[k] as f32 * (1.0 - fx) + b[k] as f32 * fx;
        let bottom = c[k] as f32 * (1.0 - fx) + d[k] as f32 * fx;
        out[k] = top * (1.0 - fy) + bottom * fy;
    }
    out
}

/// HSL (h degrees, s/l 0..1) to RGB 0..1.
fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, secs: f32) -> Vec<i16> {
        (0..(secs * SAMPLE_RATE as f32) as usize).map(|i| ((std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin() * 12_000.0) as i16).collect()
    }

    fn brightness(rgba: &[u8]) -> f32 {
        rgba.chunks_exact(4).map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).sum::<f32>() / (rgba.len() / 4) as f32 / 255.0
    }

    #[test]
    fn music_lights_it_up_and_silence_fades_it_out() {
        let mut v = Visualizer::new(160, 90);
        let music = tone(80.0, 0.1);
        for _ in 0..60 {
            v.push_audio(&music, 1);
            v.render(1.0 / 30.0);
        }
        assert!(v.bands().bass > 0.3, "{:?}", v.bands());
        let lit = brightness(v.render(1.0 / 30.0));
        assert!(lit > 0.01, "{lit}");
        v.clear_audio();
        for _ in 0..240 {
            v.render(1.0 / 30.0);
        }
        let quiet = brightness(v.render(1.0 / 30.0));
        assert!(quiet < lit, "{quiet} vs {lit}");
    }

    #[test]
    fn frames_change_and_presets_morph() {
        let mut v = Visualizer::new(64, 36);
        let music = tone(220.0, 0.05);
        v.push_audio(&music, 1);
        let a = v.render(0.033).to_vec();
        v.push_audio(&music, 1);
        let b = v.render(0.033).to_vec();
        assert_ne!(a, b);
        v.next_preset();
        assert_eq!(v.preset_name(), "Purple Haze");
        assert!(v.set_preset_by_name("vortex"));
        assert_eq!(v.preset(), 8);
        v.set_preset(-1);
        assert_eq!(v.preset_name(), "Sunrise");
        for _ in 0..60 {
            v.render(0.033);
        }
        assert_eq!(v.params, PRESETS[9]);
    }

    #[test]
    fn stereo_is_mixed_and_size_is_kept() {
        let mut v = Visualizer::new(100, 50);
        let stereo: Vec<i16> = tone(440.0, 0.05).iter().flat_map(|s| [*s, *s]).collect();
        v.push_audio(&stereo, 2);
        assert_eq!(v.render(0.033).len(), 100 * 50 * 4);
        assert!(v.recent.iter().any(|s| s.abs() > 0.1));
    }

    #[test]
    fn hsl_matches_the_js() {
        let c = hsl(120.0, 1.0, 0.5);
        assert!((c[0] - 0.0).abs() < 1e-6 && (c[1] - 1.0).abs() < 1e-6 && (c[2] - 0.0).abs() < 1e-6);
        let c = hsl(-60.0, 1.0, 0.5);
        assert!((c[0] - 1.0).abs() < 1e-6 && c[1].abs() < 1e-6 && (c[2] - 1.0).abs() < 1e-6);
    }
}
