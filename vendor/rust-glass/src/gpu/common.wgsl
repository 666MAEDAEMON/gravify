// Shared by every pipeline. Coordinates are physical pixels, y down.

struct Globals {
    size: vec2f,        // visible size
    tex_size: vec2f,    // padded texture size
    light: vec2f,       // unit vector pointing towards the light
    time: f32,
    ppp: f32,           // physical pixels per point
    quality: f32,       // 0 full, 1 reduced, 2 low
    behind_r: f32,      // what shows where the scene is not opaque
    behind_g: f32,
    behind_b: f32,
};

struct Mask {
    rect: vec4f,
    radius: vec2f,
    power: f32,
    invert: f32,
    feather: vec4f,     // left, top, right, bottom
    parent: u32,        // combined with this mask, 0 for none
    soft: f32,          // fade along the whole outline, inwards
    pad0: u32,
    pad1: u32,
    corners: vec4f,
};

@group(0) @binding(0) var<uniform> G: Globals;
@group(0) @binding(1) var<storage, read> masks: array<Mask>;
@group(0) @binding(2) var samp: sampler;

// Signed distance and outward normal of a rounded rectangle with continuous
// curvature corners (a superellipse of exponent `n`). x = distance, yz = normal.
fn sd_squircle(p: vec2f, half: vec2f, r_in: vec2f, n: f32) -> vec3f {
    let r = max(min(r_in, half), vec2f(0.001));
    let s = select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
    let q = abs(p) - (half - r);
    if (q.x > 0.0 && q.y > 0.0) {
        let u = q / r;
        let l = pow(pow(u.x, n) + pow(u.y, n), 1.0 / n);
        let k = pow(l, 1.0 - n);
        let g = vec2f(pow(u.x, n - 1.0), pow(u.y, n - 1.0)) * k / r;
        let gl = max(length(g), 1e-5);
        return vec3f((l - 1.0) / gl, s * g / gl);
    }
    let e = q - r;
    if (e.x > e.y) {
        return vec3f(e.x, s.x, 0.0);
    }
    return vec3f(e.y, 0.0, s.y);
}

// For CSS radii a single arc may extend beyond the center of the box.
// Test each corner's own square instead of choosing by quadrant.
fn panel_distance(p: vec2f, half: vec2f, radius: vec2f, power: f32, r: vec4f) -> vec3f {
    if (all(r == vec4f(0.))) { return sd_squircle(p, half, radius, power); }
    let a = half + p;
    let b = half - p;
    var q = vec2f(0.);
    var k = 0.;
    if (r.x > 0. && max(a.x,a.y) < r.x) { k = r.x; q = a - k; }
    else if (r.y > 0. && max(b.x,a.y) < r.y) { k = r.y; q = vec2f(k-b.x,a.y-k); }
    else if (r.z > 0. && max(b.x,b.y) < r.z) { k = r.z; q = k - b; }
    else if (r.w > 0. && max(a.x,b.y) < r.w) { k = r.w; q = vec2f(a.x-k,k-b.y); }
    else { return sd_squircle(p, half, vec2f(0.), 2.); }
    let d = length(q);
    return vec3f(d-k, q / max(d, 1e-6));
}

// Coverage of a pixel at signed distance `d`, over exactly one pixel. An edge
// between two pixels colors neither of the other side.
fn edge_aa(d: f32) -> f32 {
    return clamp(0.5 - d, 0.0, 1.0);
}

// Coverage of one mask, without the masks it is combined with.
fn one_mask(index: u32, p: vec2f) -> f32 {
    let m = masks[index - 1u];
    let c = (m.rect.xy + m.rect.zw) * 0.5;
    let h = (m.rect.zw - m.rect.xy) * 0.5;
    let d = panel_distance(p - c, h, m.radius, m.power, m.corners).x;
    var a = edge_aa(d);
    if (m.soft > 0.0) { a = smoothstep(0.0, 1.0, -d / m.soft); }
    if (m.invert > 0.5) {
        a = 1.0 - a;
    }
    let f = m.feather;
    if (f.x > 0.0) { a *= smoothstep(0.0, 1.0, (p.x - m.rect.x) / f.x); }
    if (f.y > 0.0) { a *= smoothstep(0.0, 1.0, (p.y - m.rect.y) / f.y); }
    if (f.z > 0.0) { a *= smoothstep(0.0, 1.0, (m.rect.z - p.x) / f.z); }
    if (f.w > 0.0) { a *= smoothstep(0.0, 1.0, (m.rect.w - p.y) / f.w); }
    return a;
}

// Coverage of a mask and every mask it is combined with, however many. A mask
// is always added after its parent, so the chain ends.
fn mask_coverage(index: u32, p: vec2f) -> f32 {
    var a = 1.0;
    var i = index;
    while (i != 0u && a > 0.0) {
        a *= one_mask(i, p);
        i = masks[i - 1u].parent;
    }
    return a;
}

fn clip_coverage(clip: vec4f, p: vec2f) -> f32 {
    if (p.x < clip.x || p.y < clip.y || p.x > clip.z || p.y > clip.w) {
        return 0.0;
    }
    return 1.0;
}

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.299, 0.587, 0.114));
}

fn quad_corner(vi: u32) -> vec2f {
    return vec2f(f32(vi & 1u), f32((vi >> 1u) & 1u));
}

fn to_ndc(p: vec2f) -> vec4f {
    let q = p / G.tex_size * 2.0 - 1.0;
    return vec4f(q.x, -q.y, 0.0, 1.0);
}
