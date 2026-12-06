//! The audio analysis a WebAudio `AnalyserNode` does (fftSize 2048, smoothing 0.8, -100..-30 dB),
//! so the bands match the browser engine: a Blackman window, an FFT, magnitude smoothed over time,
//! decibels mapped to bytes.

pub const FFT_SIZE: usize = 2048;
const SMOOTHING: f32 = 0.8;
const MIN_DB: f32 = -100.0;
const MAX_DB: f32 = -30.0;

pub struct Analyser {
    window: Vec<f32>,
    smoothed: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Default for Analyser {
    fn default() -> Self {
        let n = FFT_SIZE as f32;
        let (a0, a1, a2) = (0.42f32, 0.5f32, 0.08f32);
        let window = (0..FFT_SIZE)
            .map(|i| {
                let x = i as f32 / n;
                a0 - a1 * (std::f32::consts::TAU * x).cos() + a2 * (2.0 * std::f32::consts::TAU * x).cos()
            })
            .collect();
        Analyser { window, smoothed: vec![0.0; FFT_SIZE / 2], re: vec![0.0; FFT_SIZE], im: vec![0.0; FFT_SIZE] }
    }
}

impl Analyser {
    /// `samples`: the latest [`FFT_SIZE`] mono samples, -1..1, oldest first. Fills `freq` with the
    /// first `freq.len()` byte bins (as `getByteFrequencyData`) and `wave` with byte samples (as
    /// `getByteTimeDomainData`).
    pub fn analyse(&mut self, samples: &[f32], freq: &mut [u8], wave: &mut [u8]) {
        debug_assert_eq!(samples.len(), FFT_SIZE);
        for (i, (w, s)) in wave.iter_mut().zip(samples).enumerate() {
            let _ = i;
            *w = (128.0 * (1.0 + s)).clamp(0.0, 255.0) as u8;
        }
        for i in 0..FFT_SIZE {
            self.re[i] = samples[i] * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        let scale = 1.0 / FFT_SIZE as f32;
        for k in 0..FFT_SIZE / 2 {
            let mag = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt() * scale;
            self.smoothed[k] = SMOOTHING * self.smoothed[k] + (1.0 - SMOOTHING) * mag;
        }
        let range = MAX_DB - MIN_DB;
        for (k, f) in freq.iter_mut().enumerate().take(FFT_SIZE / 2) {
            let db = 20.0 * self.smoothed[k].max(1e-12).log10();
            *f = (255.0 * (db - MIN_DB) / range).clamp(0.0, 255.0) as u8;
        }
    }
}

/// In-place radix-2 FFT.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lands_in_its_bin() {
        let mut a = Analyser::default();
        // 48 kHz, bin width 48000/2048 = 23.4 Hz; 937.5 Hz is bin 40
        let s: Vec<f32> = (0..FFT_SIZE).map(|i| (std::f32::consts::TAU * 937.5 * i as f32 / 48_000.0).sin() * 0.5).collect();
        let (mut f, mut w) = (vec![0u8; 256], vec![0u8; FFT_SIZE]);
        for _ in 0..20 {
            a.analyse(&s, &mut f, &mut w);
        }
        let peak = f.iter().enumerate().max_by_key(|(_, v)| **v).unwrap().0;
        assert!((39..=41).contains(&peak), "{peak}");
        assert!(f[200] < f[40] / 2);
        assert_eq!(w[0], 128);
    }

    #[test]
    fn silence_reads_as_nothing() {
        let mut a = Analyser::default();
        let (mut f, mut w) = (vec![9u8; 256], vec![0u8; FFT_SIZE]);
        a.analyse(&vec![0.0; FFT_SIZE], &mut f, &mut w);
        assert!(f.iter().all(|v| *v == 0));
        assert!(w.iter().all(|v| *v == 128));
    }
}
