# vector-milkdrop

A clean-room MilkDrop-style music visualizer, rendered headless on the CPU, for [Vector](https://vectorapp.io) bots.

It's the Vector Player engine, ported from WebGL to plain Rust, so a bot on a server, with no GPU and no browser,
can show it as a camera in a voice call. It is not `.milk` preset playback: it reimplements the pipeline MilkDrop
made famous.

1. **Feedback warp**: the previous frame is re-sampled through a displaced field (zoom, rotation, a sine ripple) and
   faded toward black, so trails smear, swirl and die away. Bass pushes the zoom, so the picture breathes with the kick.
2. **Additive geometry**: an oscilloscope waveform and an audio-driven shape (ring, spiral, polygon or star) glow on top.
3. **Presets**: ten of them (Neon Bloom, Purple Haze, Solar Flare, Deep Current, Acid Tunnel, Ember Ring, Ice Shards,
   Heartbeat, Vortex, Sunrise). Switching morphs every parameter over 1.5 s.

The audio analysis matches a WebAudio `AnalyserNode` (fftSize 2048, smoothing 0.8, -100…-30 dB), so the bands are the
same as in the browser. 640×360 renders at about twice real time on one core.

## Use

```rust
let mut viz = vector_milkdrop::Visualizer::new(640, 360);
viz.push_audio(&pcm, 2);                  // 48 kHz s16, mono or interleaved stereo: what's being heard
let rgba: &[u8] = viz.render(1.0 / 30.0); // one frame, width * height * 4
viz.next_preset();                        // or set_preset(i), set_preset_by_name("Vortex")
```

### As a bot's camera (`sdk` feature)

```toml
vector-milkdrop = { git = "https://github.com/lucky-edgelord/vector-milkdrop", features = ["sdk"] }
```

```rust
let live = vector_milkdrop::sdk::Live::start(call.clone(), 640, 360).await?;
call.say_stereo(&song);
live.audio(&song, 2);   // the same samples, as they're queued; the picture follows what's heard now
```

The JavaScript and Python Vector SDKs wrap this (`connection.startVisualizer()`, `vc.start_visualizer()`).

## Try it

```sh
cargo run --release --example render_file -- song.mp3 out.mp4 "Acid Tunnel"   # needs ffmpeg
```

## License

MIT
