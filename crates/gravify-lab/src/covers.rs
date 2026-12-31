//! Procedural cover artwork drawn purely in code for the invented showcase catalogue.
//! Every image is deterministic from its URL and dimensions, with no external assets or real covers.

use gravify_model::RgbColor;
use gravify_state::{Picture, PictureAnswer, PictureRequest};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: [f32; 3],
    pub mid: [f32; 3],
    pub accent: [f32; 3],
    pub ink: [f32; 3],
}

impl Palette {
    pub fn dominant(self) -> RgbColor {
        RgbColor::new(self.bg[0] as u8, self.bg[1] as u8, self.bg[2] as u8)
    }
}

pub const PALETTES: [Palette; 12] = [
    // 0: Harbor Indigo
    Palette { bg: [34., 54., 98.], mid: [66., 104., 158.], accent: [244., 180., 116.], ink: [16., 24., 46.] },
    // 1: Amber Dusk
    Palette { bg: [132., 62., 38.], mid: [194., 108., 62.], accent: [248., 212., 146.], ink: [42., 20., 16.] },
    // 2: Forest Cedar
    Palette { bg: [28., 84., 68.], mid: [58., 136., 108.], accent: [212., 234., 184.], ink: [14., 38., 32.] },
    // 3: Plum Violet
    Palette { bg: [84., 46., 106.], mid: [134., 78., 156.], accent: [240., 178., 210.], ink: [28., 16., 40.] },
    // 4: Terracotta
    Palette { bg: [122., 54., 50.], mid: [176., 92., 76.], accent: [244., 206., 168.], ink: [40., 18., 18.] },
    // 5: Nordic Slate
    Palette { bg: [42., 68., 88.], mid: [82., 120., 144.], accent: [188., 224., 236.], ink: [18., 28., 38.] },
    // 6: Ocean Teal
    Palette { bg: [24., 86., 98.], mid: [52., 142., 152.], accent: [176., 236., 224.], ink: [12., 36., 44.] },
    // 7: Warm Ochre
    Palette { bg: [118., 86., 34.], mid: [176., 132., 58.], accent: [246., 226., 162.], ink: [40., 28., 12.] },
    // 8: Cobalt Night
    Palette { bg: [34., 64., 128.], mid: [68., 114., 196.], accent: [168., 214., 250.], ink: [14., 24., 52.] },
    // 9: Crimson Velvet
    Palette { bg: [112., 34., 56.], mid: [168., 64., 88.], accent: [246., 182., 176.], ink: [38., 12., 22.] },
    // 10: Pine Mist
    Palette { bg: [38., 74., 62.], mid: [78., 124., 106.], accent: [228., 212., 160.], ink: [16., 32., 26.] },
    // 11: Copper Rose
    Palette { bg: [108., 56., 72.], mid: [164., 98., 112.], accent: [244., 204., 190.], ink: [36., 18., 26.] },
];

pub fn palette_for(index: usize) -> Palette {
    PALETTES[index % PALETTES.len()]
}

fn hash_u64(seed: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    seed.hash(&mut h);
    h.finish()
}

fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn blend(dst: [f32; 3], src: [f32; 3], alpha: f32) -> [f32; 3] {
    mix(dst, src, alpha)
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Draws a procedural cover image for a showcase URL like `showcase://motif/palette/seed/640`.
pub fn draw(request: PictureRequest) -> PictureAnswer {
    let (width, height) = request.px;
    if width == 0 || height == 0 {
        return PictureAnswer { request, picture: None };
    }
    let trimmed = request.url.strip_prefix("showcase://").unwrap_or(&request.url).to_string();
    let parts: Vec<&str> = trimmed.split('/').collect();
    let kind = parts.first().copied().unwrap_or("art");
    let pal_idx = parts.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or_else(|| hash_u64(&trimmed) as usize);
    let seed_key = parts.get(2).copied().unwrap_or(&trimmed);
    let h = hash_u64((kind, pal_idx, seed_key));
    let pal = palette_for(pal_idx);

    let aa = 1.4 / width.min(height).max(1) as f32;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    let inv_w = 1.0 / width as f32;
    let inv_h = 1.0 / height as f32;

    for y in 0..height {
        let v = (y as f32 + 0.5) * inv_h;
        for x in 0..width {
            let u = (x as f32 + 0.5) * inv_w;
            let rgb = match kind {
                "portrait" => draw_portrait(u, v, pal, h, aa),
                "banner" => draw_banner(u, v, pal, h, aa),
                "horizon" => draw_horizon(u, v, pal, h, aa),
                "bauhaus" => draw_bauhaus(u, v, pal, h, aa),
                "vinyl" => draw_vinyl(u, v, pal, h, aa),
                "waves" => draw_waves(u, v, pal, h, aa),
                "orbit" => draw_orbit(u, v, pal, h, aa),
                "aurora" => draw_aurora(u, v, pal, h, aa),
                "prism" => draw_prism(u, v, pal, h, aa),
                "crescent" => draw_crescent(u, v, pal, h, aa),
                _ => match (h % 8) as u8 {
                    0 => draw_horizon(u, v, pal, h, aa),
                    1 => draw_bauhaus(u, v, pal, h, aa),
                    2 => draw_vinyl(u, v, pal, h, aa),
                    3 => draw_waves(u, v, pal, h, aa),
                    4 => draw_orbit(u, v, pal, h, aa),
                    5 => draw_aurora(u, v, pal, h, aa),
                    6 => draw_prism(u, v, pal, h, aa),
                    _ => draw_crescent(u, v, pal, h, aa),
                },
            };
            rgba.push(clamp_u8(rgb[0]));
            rgba.push(clamp_u8(rgb[1]));
            rgba.push(clamp_u8(rgb[2]));
            rgba.push(255);
        }
    }

    PictureAnswer { request, picture: Some(Picture::new(width, height, rgba)) }
}

fn draw_portrait(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let dist = (u - 0.46).hypot(v - 0.36);
    let mut c = mix(pal.mid, pal.ink, (dist * 1.15).clamp(0.0, 1.0));
    // Soft studio glow behind subject.
    let glow = 1.0 - smoothstep(0.05, 0.55, (u - 0.5).hypot(v - 0.42));
    c = blend(c, pal.accent, glow * 0.32);
    // Minimalist head & shoulders silhouette.
    let tilt = ((h % 7) as f32 - 3.0) * 0.012;
    let head = (u - (0.5 + tilt)).hypot(v - 0.39) - 0.165;
    let shoulders = ((u - 0.5) * 0.85).hypot((v - 0.88) * 1.35) - 0.34;
    let body = head.min(shoulders);
    let mask = 1.0 - smoothstep(-aa, aa, body);
    let shade = mix(pal.ink, pal.bg, (1.0 - v).clamp(0.0, 1.0) * 0.45);
    c = blend(c, shade, mask * 0.92);
    // Subtle rim light on one side.
    let rim = (1.0 - smoothstep(-aa * 2.0, aa * 3.0, (body + 0.012).abs())) * smoothstep(0.45, 0.72, u);
    blend(c, pal.accent, rim * 0.45)
}

fn draw_banner(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.ink, pal.bg, (u * 0.7 + (1.0 - v) * 0.4).clamp(0.0, 1.0));
    let phase = (h % 13) as f32 * 0.4;
    for i in 0..3 {
        let f = i as f32;
        let wave = 0.52 + f * 0.14 + 0.07 * (u * (4.0 + f * 1.5) + phase + f).sin();
        let mask = smoothstep(wave - aa * 2.0, wave + aa * 2.0, v);
        let tone = mix(pal.mid, pal.ink, 0.3 + f * 0.25);
        c = blend(c, tone, mask * 0.65);
    }
    let orb = (u - 0.78).hypot((v - 0.34) * 0.56) - 0.12;
    let orb_fill = 1.0 - smoothstep(-aa, aa, orb);
    blend(c, pal.accent, orb_fill * 0.75)
}

fn draw_horizon(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.bg, pal.mid, (v * 1.15).clamp(0.0, 1.0));
    let sx = 0.34 + ((h % 9) as f32) * 0.04;
    let sy = 0.38;
    let sun = (u - sx).hypot(v - sy) - 0.17;
    let glow = 1.0 - smoothstep(0.0, 0.35, sun.max(0.0));
    c = blend(c, pal.accent, glow * 0.35);
    c = blend(c, pal.accent, (1.0 - smoothstep(-aa, aa, sun)) * 0.94);

    let phase = (h % 17) as f32 * 0.5;
    let ridge1 = 0.58 + 0.055 * (u * 5.2 + phase).sin() + 0.025 * (u * 11.0).cos();
    let ridge2 = 0.72 + 0.04 * (u * 4.0 + phase + 1.8).cos();
    let m1 = smoothstep(ridge1 - aa, ridge1 + aa, v);
    let m2 = smoothstep(ridge2 - aa, ridge2 + aa, v);
    c = blend(c, mix(pal.bg, pal.ink, 0.55), m1);
    c = blend(c, pal.ink, m2 * 0.92);

    // Subtle reflection stripe in lower foreground.
    if v > ridge2 + 0.03 {
        let shimmer = (1.0 - smoothstep(0.0, 0.18, (u - sx).abs())) * (0.5 + 0.5 * (v * 95.0).sin());
        c = blend(c, pal.accent, shimmer * 0.22);
    }
    c
}

fn draw_bauhaus(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.ink, pal.bg, (u * 0.5 + v * 0.5).clamp(0.0, 1.0));
    let diag = u * 0.85 + v * 0.55 - 0.72;
    c = blend(c, pal.mid, smoothstep(-aa, aa, diag) * 0.82);

    let cx = if h.is_multiple_of(2) { 0.38 } else { 0.62 };
    let circle = (u - cx).hypot(v - 0.44) - 0.24;
    c = blend(c, pal.accent, (1.0 - smoothstep(-aa, aa, circle)) * 0.92);

    let bar_x = if h.is_multiple_of(2) { 0.68 } else { 0.32 };
    let bar = sd_rounded_box(u - bar_x, v - 0.56, 0.075, 0.28, 0.03);
    c = blend(c, pal.ink, (1.0 - smoothstep(-aa, aa, bar)) * 0.88);

    let dot = (u - bar_x).hypot(v - 0.20) - 0.055;
    blend(c, [245.0, 245.0, 242.0], (1.0 - smoothstep(-aa, aa, dot)) * 0.9)
}

fn draw_vinyl(u: f32, v: f32, pal: Palette, _h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.bg, pal.mid, (u * 0.4 + v * 0.8).clamp(0.0, 1.0));
    // Soft geometric sleeve frame.
    let frame = sd_rounded_box(u - 0.5, v - 0.5, 0.42, 0.42, 0.02);
    let border = 1.0 - smoothstep(0.0, aa * 2.0, frame.abs() - 0.004);
    c = blend(c, pal.accent, border * 0.28);

    let d = (u - 0.5).hypot(v - 0.5);
    let disc = 1.0 - smoothstep(0.36 - aa, 0.36 + aa, d);
    let groove = 0.5 + 0.5 * (d * 170.0).sin();
    let sheen = 0.5 + 0.5 * ((u - 0.5).atan2(v - 0.5) * 2.0 + 0.8).cos();
    let vinyl_rgb = mix([20.0, 22.0, 26.0], [46.0, 48.0, 56.0], groove * 0.35 + sheen * 0.28);
    c = blend(c, vinyl_rgb, disc);

    let label = 1.0 - smoothstep(0.145 - aa, 0.145 + aa, d);
    c = blend(c, pal.accent, label);
    let hole = 1.0 - smoothstep(0.032 - aa, 0.032 + aa, d);
    blend(c, pal.ink, hole)
}

fn draw_waves(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.ink, pal.bg, (1.0 - (u - 0.5).hypot(v - 0.5) * 1.1).clamp(0.0, 1.0));
    let bars = 9usize;
    let margin = 0.16;
    let span = 1.0 - 2.0 * margin;
    let step = span / (bars as f32 - 1.0);
    for i in 0..bars {
        let bx = margin + i as f32 * step;
        let phase = hash_u64((h, i)) % 100;
        let env = 1.0 - ((i as f32 / (bars as f32 - 1.0)) - 0.5).abs() * 1.25;
        let half_h = (0.09 + (phase as f32 / 100.0) * 0.22 * env).clamp(0.07, 0.32);
        let d = sd_rounded_box(u - bx, v - 0.5, 0.022, half_h, 0.02);
        let fill = 1.0 - smoothstep(-aa, aa, d);
        let tone = mix(pal.mid, pal.accent, i as f32 / (bars as f32 - 1.0));
        c = blend(c, tone, fill * 0.94);
    }
    c
}

fn draw_orbit(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.bg, pal.ink, ((u - 0.5).hypot(v - 0.5) * 1.35).clamp(0.0, 1.0));
    let cx = 0.5 + (((h % 5) as f32) - 2.0) * 0.02;
    let cy = 0.5;
    let d = (u - cx).hypot(v - cy);
    for (r, w, alpha) in [(0.14, 0.008, 0.75), (0.25, 0.007, 0.55), (0.37, 0.006, 0.38)] {
        let ring = 1.0 - smoothstep(w - aa, w + aa, (d - r).abs());
        c = blend(c, pal.accent, ring * alpha);
    }
    let core = 1.0 - smoothstep(0.075 - aa, 0.075 + aa, d);
    c = blend(c, pal.mid, core * 0.95);
    let angle = ((h % 360) as f32).to_radians();
    let px = cx + 0.25 * angle.cos();
    let py = cy + 0.25 * angle.sin();
    let sat = 1.0 - smoothstep(0.042 - aa, 0.042 + aa, (u - px).hypot(v - py));
    blend(c, pal.accent, sat)
}

fn draw_aurora(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.ink, pal.bg, v.clamp(0.0, 1.0));
    let p = (h % 11) as f32 * 0.55;
    for i in 0..4 {
        let f = i as f32;
        let center = 0.26 + f * 0.16 + 0.08 * (u * (3.2 + f * 0.9) + p + f).sin();
        let band = 1.0 - smoothstep(0.03, 0.14 + aa, (v - center).abs());
        let tone = if i % 2 == 0 { pal.mid } else { pal.accent };
        c = blend(c, tone, band * (0.48 - f * 0.06));
    }
    c
}

fn draw_prism(u: f32, v: f32, pal: Palette, _h: u64, aa: f32) -> [f32; 3] {
    let mut c = mix(pal.bg, pal.ink, (u * 0.35 + v * 0.75).clamp(0.0, 1.0));
    let dx = (u - 0.5).abs();
    let dy = (v - 0.5).abs();
    let diamond = dx + dy;
    let outer = 1.0 - smoothstep(0.36 - aa, 0.36 + aa, diamond);
    c = blend(c, pal.mid, outer * 0.88);
    let inner = 1.0 - smoothstep(0.22 - aa, 0.22 + aa, diamond);
    c = blend(c, pal.accent, inner * 0.92);
    let core = 1.0 - smoothstep(0.09 - aa, 0.09 + aa, diamond);
    blend(c, pal.ink, core * 0.85)
}

fn draw_crescent(u: f32, v: f32, pal: Palette, h: u64, aa: f32) -> [f32; 3] {
    let split = if h.is_multiple_of(2) { u } else { v };
    let mut c = mix(pal.ink, pal.bg, smoothstep(0.49 - aa, 0.51 + aa, split));
    let big = (u - 0.48).hypot(v - 0.5) - 0.27;
    let cut = (u - 0.58).hypot(v - 0.45) - 0.22;
    let crescent = big.max(-cut);
    let fill = 1.0 - smoothstep(-aa, aa, crescent);
    c = blend(c, pal.accent, fill * 0.95);
    let accent_bar = sd_rounded_box(u - 0.5, v - 0.84, 0.24, 0.014, 0.008);
    blend(c, pal.mid, (1.0 - smoothstep(-aa, aa, accent_bar)) * 0.85)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_are_deterministic_and_non_uniform() {
        for url in [
            "showcase://art/0/harbor/128",
            "showcase://art/1/satellites/128",
            "showcase://art/2/cedar/128",
            "showcase://art/3/tram/128",
            "showcase://art/4/copper/128",
            "showcase://art/5/winter/128",
            "showcase://art/6/sunlit/128",
            "showcase://art/7/tide/128",
            "showcase://portrait/8/nora/128",
            "showcase://banner/0/harbor/128",
        ] {
            let req = PictureRequest { url: url.into(), px: (96, 96), high: false };
            let a = draw(req.clone()).picture.expect("drawn cover");
            let b = draw(req).picture.expect("drawn cover");
            assert_eq!(a.rgba, b.rgba, "{url} must be deterministic");
            assert_eq!(a.rgba.len(), 96 * 96 * 4);
            let first = &a.rgba[0..4];
            assert!(a.rgba.as_chunks::<4>().0.iter().any(|px| px != first), "{url} must not be flat");
        }
    }
}
