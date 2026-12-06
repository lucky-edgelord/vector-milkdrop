//! The visualizer as a Vector bot's camera.
//!
//! Hand [`Live`] the audio as you queue it in the call; it shows what listeners are hearing *now*,
//! not what was just queued, by reading how much is still waiting to be sent.
//!
//! ```no_run
//! # async fn f(call: std::sync::Arc<vector_sdk::voice::VoiceCall>, song: Vec<i16>) -> vector_sdk::Result<()> {
//! let live = vector_milkdrop::sdk::Live::start(call.clone(), 640, 360).await?;
//! call.say_stereo(&song);
//! live.audio(&song, 2);            // the same samples, as they're queued
//! live.next_preset();
//! # Ok(()) }
//! ```

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vector_sdk::voice::{VideoFrames, VideoKind, VideoShare, VoiceCall};

use crate::{Visualizer, FFT_SIZE, SAMPLE_RATE};

/// Frames a second the camera is drawn at.
pub const FPS: u32 = 30;

struct Inner {
    viz: Mutex<Visualizer>,
    /// Mono samples queued so far, oldest first; `base` is the index of the first one kept.
    queued: Mutex<(VecDeque<i16>, u64)>,
    total: AtomicU64,
    stop: AtomicBool,
}

/// A visualizer being sent as the bot's camera. Stop it with [`stop`](Self::stop) or by dropping it.
pub struct Live {
    inner: Arc<Inner>,
    share: Option<VideoShare>,
}

impl Live {
    /// Share a `width` x `height` visualizer as `call`'s camera.
    pub async fn start(call: Arc<VoiceCall>, width: u32, height: u32) -> vector_sdk::Result<Live> {
        Self::start_as(call, width, height, VideoKind::Camera).await
    }

    /// [`start`](Self::start) as the camera or the screen.
    pub async fn start_as(call: Arc<VoiceCall>, width: u32, height: u32, kind: VideoKind) -> vector_sdk::Result<Live> {
        let (w, h) = (width.max(2) & !1, height.max(2) & !1);
        let (share, frames) = call.share_frames_as(w, h, kind).await?;
        let mut live = Live::new(frames, move || call.queued());
        live.share = Some(share);
        Ok(live)
    }

    /// Draw into `frames`, a picture source from `share_frames`. `queued` says how much audio the
    /// call still has waiting to be sent, so the picture follows what's being heard.
    pub fn new(frames: VideoFrames, queued: impl Fn() -> Duration + Send + 'static) -> Live {
        let (w, h) = frames.size();
        let inner = Arc::new(Inner {
            viz: Mutex::new(Visualizer::new(w, h)),
            queued: Mutex::new((VecDeque::new(), 0)),
            total: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });
        let worker = inner.clone();
        // A thread, not a task: rendering is CPU work and must not hold up the runtime.
        let _ = std::thread::Builder::new().name("vector-milkdrop".into()).spawn(move || draw(worker, frames, queued));
        Live { inner, share: None }
    }

    /// The audio just queued in the call, 48 kHz signed 16-bit, `channels` 1 or 2 (interleaved).
    pub fn audio(&self, pcm: &[i16], channels: u16) {
        let ch = channels.max(1) as usize;
        let mut q = self.inner.queued.lock().unwrap_or_else(|e| e.into_inner());
        for f in pcm.chunks_exact(ch) {
            q.0.push_back((f.iter().map(|s| *s as i32).sum::<i32>() / ch as i32) as i16);
        }
        self.inner.total.fetch_add((pcm.len() / ch) as u64, Ordering::SeqCst);
    }

    /// Forget queued audio (the call's queue was dropped: a skip, a stop).
    pub fn hush(&self) {
        let mut q = self.inner.queued.lock().unwrap_or_else(|e| e.into_inner());
        let total = self.inner.total.load(Ordering::SeqCst);
        q.0.clear();
        q.1 = total;
    }

    pub fn set_preset(&self, index: i64) {
        self.viz().set_preset(index);
    }
    pub fn set_preset_by_name(&self, name: &str) -> bool {
        self.viz().set_preset_by_name(name)
    }
    pub fn next_preset(&self) {
        self.viz().next_preset();
    }
    pub fn prev_preset(&self) {
        self.viz().prev_preset();
    }
    pub fn preset_name(&self) -> &'static str {
        self.viz().preset_name()
    }
    pub fn frames_drawn(&self) -> u64 {
        self.viz().frame_count()
    }
    pub fn stop(self) {}

    fn viz(&self) -> std::sync::MutexGuard<'_, Visualizer> {
        self.inner.viz.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.share.take();
    }
}

fn draw(inner: Arc<Inner>, frames: VideoFrames, queued: impl Fn() -> Duration) {
    let step = Duration::from_secs_f64(1.0 / FPS as f64);
    let mut next = Instant::now();
    let mut last = Instant::now();
    let mut window = vec![0i16; FFT_SIZE];
    while !inner.stop.load(Ordering::SeqCst) {
        let waiting = (queued().as_secs_f64() * SAMPLE_RATE as f64) as u64;
        {
            let mut q = inner.queued.lock().unwrap_or_else(|e| e.into_inner());
            let total = inner.total.load(Ordering::SeqCst);
            let heard = total.saturating_sub(waiting).max(q.1);
            let (buf, base) = &mut *q;
            let keep_from = heard.saturating_sub(FFT_SIZE as u64);
            while *base < keep_from && !buf.is_empty() {
                buf.pop_front();
                *base += 1;
            }
            for (i, w) in window.iter_mut().enumerate() {
                let at = (heard + i as u64).checked_sub(FFT_SIZE as u64);
                *w = at.and_then(|at| at.checked_sub(*base)).and_then(|i| buf.get(i as usize)).copied().unwrap_or(0);
            }
        }
        let now = Instant::now();
        let dt = (now - last).as_secs_f32();
        last = now;
        let ok = {
            let mut viz = inner.viz.lock().unwrap_or_else(|e| e.into_inner());
            viz.push_audio(&window, 1);
            frames.push_rgba(viz.render(dt))
        };
        if !ok {
            return;
        }
        next += step;
        match next.checked_duration_since(Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            None => next = Instant::now(),
        }
    }
}
