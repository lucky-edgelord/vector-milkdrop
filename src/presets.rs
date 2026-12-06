//! The presets: plain readable values. Hues are degrees; `wave_color` / `shape_color` are offsets
//! from the drifting `hue_base`.

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Ring,
    Spiral,
    Polygon,
    Star,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preset {
    pub name: &'static str,
    pub shape: Shape,
    pub zoom: f32,
    pub rot_speed: f32,
    pub warp_amp: f32,
    pub warp_freq: f32,
    pub decay: f32,
    pub hue_base: f32,
    pub hue_speed: f32,
    pub wave_color: f32,
    pub shape_color: f32,
    pub bass_zoom: f32,
}

macro_rules! p {
    ($n:expr, $s:ident, $z:expr, $r:expr, $wa:expr, $wf:expr, $d:expr, $hb:expr, $hs:expr, $wc:expr, $sc:expr, $bz:expr) => {
        Preset { name: $n, shape: Shape::$s, zoom: $z, rot_speed: $r, warp_amp: $wa, warp_freq: $wf, decay: $d, hue_base: $hb, hue_speed: $hs, wave_color: $wc, shape_color: $sc, bass_zoom: $bz }
    };
}

pub const PRESETS: [Preset; 10] = [
    p!("Neon Bloom", Ring, 1.020, 0.10, 0.020, 3.0, 0.96, 150.0, 4.0, 0.0, 60.0, 0.15),
    p!("Purple Haze", Spiral, 1.030, -0.15, 0.040, 5.0, 0.94, 280.0, 6.0, 40.0, 120.0, 0.20),
    p!("Solar Flare", Polygon, 1.010, 0.30, 0.015, 2.0, 0.97, 30.0, 8.0, 20.0, 300.0, 0.25),
    p!("Deep Current", Ring, 1.005, 0.05, 0.060, 7.0, 0.92, 200.0, 2.0, 180.0, 20.0, 0.10),
    p!("Acid Tunnel", Spiral, 1.050, 0.50, 0.030, 4.0, 0.95, 90.0, 12.0, 60.0, 200.0, 0.30),
    p!("Ember Ring", Ring, 1.020, -0.08, 0.025, 6.0, 0.96, 10.0, 3.0, 0.0, 45.0, 0.18),
    p!("Ice Shards", Polygon, 1.015, 0.20, 0.050, 8.0, 0.93, 190.0, 5.0, 200.0, 280.0, 0.12),
    p!("Heartbeat", Star, 1.030, 0.00, 0.010, 2.0, 0.97, 340.0, 2.0, 340.0, 0.0, 0.40),
    p!("Vortex", Spiral, 1.040, 0.80, 0.020, 3.0, 0.95, 260.0, 10.0, 100.0, 320.0, 0.22),
    p!("Sunrise", Ring, 1.010, 0.06, 0.035, 4.0, 0.96, 45.0, 3.0, 20.0, 200.0, 0.15),
];

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Shortest-arc lerp for cyclic hues (350 -> 10 goes through 0, not 180).
fn lerp_hue(a: f32, b: f32, t: f32) -> f32 {
    let d = (b - a + 540.0).rem_euclid(360.0) - 180.0;
    (a + d * t + 360.0).rem_euclid(360.0)
}

pub(crate) fn blend(from: &Preset, to: &Preset, t: f32) -> Preset {
    Preset {
        name: to.name,
        shape: if t >= 0.5 { to.shape } else { from.shape },
        zoom: lerp(from.zoom, to.zoom, t),
        rot_speed: lerp(from.rot_speed, to.rot_speed, t),
        warp_amp: lerp(from.warp_amp, to.warp_amp, t),
        warp_freq: lerp(from.warp_freq, to.warp_freq, t),
        decay: lerp(from.decay, to.decay, t),
        hue_base: lerp_hue(from.hue_base, to.hue_base, t),
        hue_speed: lerp(from.hue_speed, to.hue_speed, t),
        wave_color: lerp_hue(from.wave_color, to.wave_color, t),
        shape_color: lerp_hue(from.shape_color, to.shape_color, t),
        bass_zoom: lerp(from.bass_zoom, to.bass_zoom, t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hues_take_the_short_way_round() {
        assert!((lerp_hue(350.0, 10.0, 0.5) - 0.0).abs() < 1e-4);
        assert!((lerp_hue(10.0, 350.0, 0.5) - 0.0).abs() < 1e-4);
        assert!((lerp_hue(90.0, 270.0, 0.25) - 135.0).abs() < 1e-4 || (lerp_hue(90.0, 270.0, 0.25) - 45.0).abs() < 1e-4);
    }
}
