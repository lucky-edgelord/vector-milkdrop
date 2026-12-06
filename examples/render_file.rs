//! Render a song's visualizer to a video file (needs ffmpeg on the PATH).
//!
//! ```sh
//! cargo run --release --example render_file -- song.mp3 out.mp4 [preset name or number]
//! ```
use std::io::{Read, Write};
use std::process::{Command, Stdio};

use vector_milkdrop::{Visualizer, SAMPLE_RATE};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (input, output) = (args.first().expect("usage: render_file <audio> <out.mp4> [preset]"), args.get(1).expect("an output file"));
    let (w, h, fps) = (640u32, 360u32, 30u32);
    let mut viz = Visualizer::new(w, h);
    if let Some(p) = args.get(2) {
        if !viz.set_preset_by_name(p) {
            viz.set_preset(p.parse().expect("a preset name or number"));
        }
    }
    let mut dec = Command::new("ffmpeg")
        .args(["-v", "error", "-i", input, "-f", "s16le", "-ac", "2", "-ar", &SAMPLE_RATE.to_string(), "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let mut enc = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-r", &fps.to_string(), "-i", "pipe:0"])
        .args(["-i", input, "-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", output])
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let per_frame = (SAMPLE_RATE / fps) as usize * 2 * 2;
    let (mut pcm_in, mut video) = (dec.stdout.take().unwrap(), enc.stdin.take().unwrap());
    let mut bytes = vec![0u8; per_frame];
    let mut frames = 0;
    while pcm_in.read_exact(&mut bytes).is_ok() {
        let pcm: Vec<i16> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        viz.push_audio(&pcm, 2);
        if video.write_all(viz.render(1.0 / fps as f32)).is_err() {
            break;
        }
        frames += 1;
    }
    drop(video);
    enc.wait().ok();
    println!("{frames} frames, preset {}", viz.preset_name());
}
