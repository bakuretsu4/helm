//! Animated, multi-colour ASCII scenes: a koi pond, an aurora and fireflies. A scene is drawn as vector
//! shapes in a virtual pixel space, then rasterised onto a character grid where every cell keeps its own
//! glyph and colour. Everything is a pure function of the time `t` in seconds, so there is no state to keep
//! and a frame can be drawn (or tested) at any moment.

use std::f32::consts::{PI, TAU};

/// `(config name, label)` of every scene.
pub const SCENES: &[(&str, &str)] = &[("koi", "Koi pond"), ("aurora", "Aurora"), ("fireflies", "Fireflies")];

pub fn is_scene(name: &str) -> bool {
    SCENES.iter().any(|(n, _)| *n == name)
}

type P = (f32, f32);

/// One frame: rows of `(glyph, #rrggbb)` cells.
pub type Grid = Vec<Vec<(char, u32)>>;

/// A colour with an opacity, `(0xrrggbb, alpha)`.
type Paint = (u32, f32);

fn col(rgb_hex: u32, alpha: f32) -> Paint {
    (rgb_hex, alpha)
}

/// Deterministic noise in `0..1`.
fn noise(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ 0x27D4_EB2F;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}
fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}
fn mul(a: P, k: f32) -> P {
    (a.0 * k, a.1 * k)
}
fn len(a: P) -> f32 {
    a.0.hypot(a.1)
}
fn unit(a: P) -> P {
    let l = len(a);
    if l < 1e-6 { (1.0, 0.0) } else { (a.0 / l, a.1 / l) }
}
fn rot(a: P, angle: f32) -> P {
    let (s, c) = angle.sin_cos();
    (a.0 * c - a.1 * s, a.0 * s + a.1 * c)
}
fn normal(d: P) -> P {
    (-d.1, d.0)
}

fn rgbf(hex: u32) -> [f32; 3] {
    [((hex >> 16) & 0xff) as f32, ((hex >> 8) & 0xff) as f32, (hex & 0xff) as f32]
}

fn mix(a: u32, b: u32, k: f32) -> u32 {
    let (a, b, k) = (rgbf(a), rgbf(b), k.clamp(0.0, 1.0));
    let ch = |i: usize| (a[i] + (b[i] - a[i]) * k).round() as u32;
    (ch(0) << 16) | (ch(1) << 8) | ch(2)
}

fn ellipse(c: P, along: P, a: f32, b: f32, steps: usize) -> Vec<P> {
    let n = normal(along);
    (0..steps)
        .map(|k| {
            let th = TAU * k as f32 / steps as f32;
            add(c, add(mul(along, a * th.cos()), mul(n, b * th.sin())))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Character raster

/// A glyph is only replaced by a shape that covers its cell at least this much; fainter shapes just tint.
const GLYPH_MIN_ALPHA: f32 = 0.12;

struct Raster {
    cols: usize,
    rows: usize,
    /// Cell size in virtual pixels.
    cw: f32,
    ch: f32,
    glyphs: Vec<char>,
    rgb: Vec<[f32; 3]>,
}

impl Raster {
    fn new(cols: usize, rows: usize, cw: f32, ch: f32) -> Self {
        Self { cols, rows, cw, ch, glyphs: vec![' '; cols * rows], rgb: vec![[0.0; 3]; cols * rows] }
    }

    fn put(&mut self, x: usize, y: usize, glyph: Option<char>, (hex, alpha): Paint) {
        if x >= self.cols || y >= self.rows || alpha <= 0.01 {
            return;
        }
        let i = y * self.cols + x;
        let new = rgbf(hex);
        let a = alpha.min(1.0);
        for k in 0..3 {
            self.rgb[i][k] += (new[k] - self.rgb[i][k]) * a;
        }
        if let Some(g) = glyph {
            if a >= GLYPH_MIN_ALPHA {
                self.glyphs[i] = g;
            }
        }
    }

    /// Fills the polygon (even-odd) on the cells whose centres it covers.
    fn poly(&mut self, points: &[P], glyph: Option<char>, paint: Paint) {
        if points.len() < 3 || paint.1 <= 0.01 {
            return;
        }
        let (min_y, max_y) = points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
        let first = ((min_y / self.ch) - 0.5).ceil().max(0.0) as usize;
        let last = (((max_y / self.ch) - 0.5).floor().max(-1.0) + 1.0) as usize;
        let mut xs: Vec<f32> = Vec::with_capacity(8);
        for y in first..last.min(self.rows) {
            let yc = (y as f32 + 0.5) * self.ch;
            xs.clear();
            let mut j = points.len() - 1;
            for i in 0..points.len() {
                let (a, b) = (points[i], points[j]);
                if (a.1 <= yc) != (b.1 <= yc) {
                    xs.push(a.0 + (yc - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
                j = i;
            }
            xs.sort_by(|p, q| p.total_cmp(q));
            for pair in xs.chunks_exact(2) {
                let from = ((pair[0] / self.cw) - 0.5).ceil().max(0.0) as usize;
                let to = (((pair[1] / self.cw) - 0.5).floor() + 1.0).max(0.0) as usize;
                for x in from..to.min(self.cols) {
                    self.put(x, y, glyph, paint);
                }
            }
        }
    }

    fn cells_near(&self, c: P, reach: f32) -> impl Iterator<Item = (usize, usize, f32)> + use<> {
        let (cw, ch, cols, rows) = (self.cw, self.ch, self.cols, self.rows);
        let x0 = (((c.0 - reach) / cw).floor().max(0.0)) as usize;
        let x1 = ((((c.0 + reach) / cw).ceil()).max(0.0) as usize).min(cols);
        let y0 = (((c.1 - reach) / ch).floor().max(0.0)) as usize;
        let y1 = ((((c.1 + reach) / ch).ceil()).max(0.0) as usize).min(rows);
        (y0..y1).flat_map(move |y| {
            (x0..x1).map(move |x| {
                let centre = ((x as f32 + 0.5) * cw, (y as f32 + 0.5) * ch);
                (x, y, (centre.0 - c.0).hypot(centre.1 - c.1))
            })
        })
    }

    /// A disc; the cell holding its centre is always included, so tiny discs (eyes, sparks) still show.
    fn disc(&mut self, c: P, r: f32, glyph: Option<char>, paint: Paint) {
        let home = ((c.0 / self.cw).floor(), (c.1 / self.ch).floor());
        let cells: Vec<(usize, usize, f32)> = self.cells_near(c, r.max(self.cw)).collect();
        for (x, y, d) in cells {
            if d <= r || (x as f32 == home.0 && y as f32 == home.1) {
                self.put(x, y, glyph, paint);
            }
        }
    }

    /// A circle outline about one cell thick.
    fn ring(&mut self, c: P, r: f32, glyph: Option<char>, paint: Paint) {
        let thick = 0.5 * self.ch;
        let cells: Vec<(usize, usize, f32)> = self.cells_near(c, r + thick).collect();
        for (x, y, d) in cells {
            if (d - r).abs() <= thick {
                self.put(x, y, glyph, paint);
            }
        }
    }

    fn finish(self) -> Grid {
        let to_hex = |c: [f32; 3]| ((c[0].round() as u32) << 16) | ((c[1].round() as u32) << 8) | c[2].round() as u32;
        self.glyphs
            .chunks(self.cols)
            .zip(self.rgb.chunks(self.cols))
            .map(|(g, c)| g.iter().zip(c).map(|(g, c)| (*g, to_hex(*c))).collect())
            .collect()
    }
}

/// Draws `scene` at time `t` onto a `cols` x `rows` grid whose cells are `cell_w` x `cell_h` px on screen.
pub fn render(scene: &str, t: f32, cols: usize, rows: usize, cell_w: f32, cell_h: f32) -> Grid {
    let mut r = Raster::new(cols.max(1), rows.max(1), cell_w, cell_h);
    let (w, h) = (r.cols as f32 * cell_w, r.rows as f32 * cell_h);
    match scene {
        "aurora" => aurora(&mut r, t, w, h),
        "fireflies" => fireflies(&mut r, t, w, h),
        _ => pond(&mut r, t, w, h),
    }
    r.finish()
}

/// Size of fish, pads and ripples for a window of `w` x `h` virtual px.
fn scale_for(w: f32, h: f32) -> f32 {
    (w.min(h) / 520.0).clamp(0.8, 2.8)
}

// ---------------------------------------------------------------------------------------------
// Koi pond

const SPINE: usize = 16;

struct Patch {
    /// Position along the body, 0 nose to 1 tail.
    s: f32,
    /// Sideways shift as a fraction of the body's half-width.
    off: f32,
    /// Half-length as a fraction of the fish length, and half-width as a fraction of the widest half-width.
    ra: f32,
    rb: f32,
    color: u32,
}

struct Koi {
    base: u32,
    /// Fin and tail colour.
    fin: u32,
    patches: &'static [Patch],
    /// Fish length in px at scale 1.
    length: f32,
    /// Centre of the circuit as fractions of the window, and how far the centre drifts (also fractions).
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
    /// Circuit radius as a fraction of the window's shorter side.
    r: f32,
    /// Signed angular speed around the circuit in rad/s: the sign is the swimming direction.
    turn: f32,
    /// Rates of the centre drift / radius breathing and of the heading wobble, and two phases.
    wc: f32,
    wm: f32,
    px: f32,
    py: f32,
}

const RED: u32 = 0xe4432b;
const WHITE: u32 = 0xf7f3ea;
const BLACK: u32 = 0x1b1a22;
const ORANGE: u32 = 0xf2782f;
const GOLD: u32 = 0xe9b43c;

const KOHAKU_A: &[Patch] = &[
    Patch { s: 0.14, off: 0.0, ra: 0.10, rb: 0.80, color: RED },
    Patch { s: 0.42, off: 0.25, ra: 0.12, rb: 0.70, color: RED },
    Patch { s: 0.68, off: -0.2, ra: 0.09, rb: 0.55, color: RED },
];
const KOHAKU_B: &[Patch] = &[
    Patch { s: 0.2, off: -0.15, ra: 0.14, rb: 0.85, color: RED },
    Patch { s: 0.55, off: 0.1, ra: 0.10, rb: 0.60, color: RED },
];
const SANKE: &[Patch] = &[
    Patch { s: 0.12, off: 0.0, ra: 0.08, rb: 0.75, color: RED },
    Patch { s: 0.36, off: -0.3, ra: 0.11, rb: 0.65, color: RED },
    Patch { s: 0.52, off: 0.3, ra: 0.07, rb: 0.45, color: BLACK },
    Patch { s: 0.62, off: -0.25, ra: 0.06, rb: 0.40, color: BLACK },
    Patch { s: 0.78, off: 0.1, ra: 0.06, rb: 0.35, color: RED },
];
const SHOWA: &[Patch] = &[
    Patch { s: 0.13, off: 0.0, ra: 0.09, rb: 0.8, color: RED },
    Patch { s: 0.38, off: 0.15, ra: 0.13, rb: 0.7, color: WHITE },
    Patch { s: 0.6, off: -0.2, ra: 0.10, rb: 0.6, color: RED },
    Patch { s: 0.8, off: 0.0, ra: 0.07, rb: 0.4, color: WHITE },
];
const OGON: &[Patch] = &[
    Patch { s: 0.3, off: 0.0, ra: 0.2, rb: 0.5, color: 0xf6d36e },
    Patch { s: 0.66, off: 0.1, ra: 0.12, rb: 0.4, color: 0xf6d36e },
];
const TANCHO: &[Patch] = &[Patch { s: 0.09, off: 0.0, ra: 0.045, rb: 0.5, color: RED }];
const HI: &[Patch] = &[
    Patch { s: 0.35, off: 0.2, ra: 0.12, rb: 0.5, color: 0xd9531e },
    Patch { s: 0.6, off: -0.2, ra: 0.1, rb: 0.45, color: 0xd9531e },
];

const KOI: &[Koi] = &[
    Koi { base: WHITE, fin: 0xf4ece0, patches: KOHAKU_A, length: 190.0, cx: 0.34, cy: 0.45, dx: 0.10, dy: 0.08, r: 0.21, turn: 0.34, wc: 0.031, wm: 0.115, px: 0.3, py: 1.7 },
    Koi { base: WHITE, fin: 0xf4ece0, patches: SANKE, length: 175.0, cx: 0.68, cy: 0.55, dx: 0.08, dy: 0.08, r: 0.19, turn: -0.38, wc: 0.027, wm: 0.139, px: 2.1, py: 0.4 },
    Koi { base: BLACK, fin: 0x3a3844, patches: SHOWA, length: 160.0, cx: 0.5, cy: 0.32, dx: 0.14, dy: 0.06, r: 0.17, turn: 0.42, wc: 0.035, wm: 0.097, px: 4.0, py: 2.6 },
    Koi { base: GOLD, fin: 0xf3c764, patches: OGON, length: 150.0, cx: 0.28, cy: 0.68, dx: 0.08, dy: 0.06, r: 0.18, turn: -0.40, wc: 0.029, wm: 0.157, px: 5.2, py: 3.3 },
    Koi { base: WHITE, fin: 0xf4ece0, patches: TANCHO, length: 140.0, cx: 0.76, cy: 0.28, dx: 0.06, dy: 0.05, r: 0.16, turn: -0.45, wc: 0.033, wm: 0.123, px: 1.0, py: 5.1 },
    Koi { base: ORANGE, fin: 0xf59a5a, patches: HI, length: 130.0, cx: 0.55, cy: 0.72, dx: 0.12, dy: 0.05, r: 0.17, turn: 0.43, wc: 0.025, wm: 0.141, px: 3.4, py: 0.9 },
    Koi { base: WHITE, fin: 0xf4ece0, patches: KOHAKU_B, length: 120.0, cx: 0.20, cy: 0.30, dx: 0.04, dy: 0.05, r: 0.15, turn: -0.50, wc: 0.037, wm: 0.131, px: 0.8, py: 4.4 },
];

impl Koi {
    /// Where the head is at time `t`: a wide, unhurried circuit whose centre drifts and whose radius and
    /// speed breathe, so no two laps match. The turning radius never drops below about one body length,
    /// so the spine never folds.
    fn head(&self, t: f32, w: f32, h: f32) -> P {
        let m = w.min(h);
        let heading = self.px + self.turn * t + self.turn.signum() * 0.7 * (self.wm * t + self.py).sin();
        let radius = self.r * m * (1.0 + 0.18 * (self.wc * 1.7 * t + self.px).sin());
        let centre = (self.cx * w + self.dx * w * (self.wc * t + self.py).sin(), self.cy * h + self.dy * h * (self.wc * 1.3 * t + self.px).cos());
        (centre.0 + radius * heading.cos(), centre.1 + radius * heading.sin())
    }
}

/// Half-width of the body at `s` (0 nose .. 1 tail) in units of the widest half-width.
fn profile(s: f32) -> f32 {
    ((PI * s.clamp(0.0, 1.0).powf(0.65)).sin().max(0.0).powf(0.9) * (1.0 - 0.45 * s)).max(0.04)
}

struct Shape {
    spine: Vec<P>,
    dir: Vec<P>,
    /// Widest half-width in px.
    widest: f32,
    length: f32,
}

/// The fish's spine at time `t`: points trailing the head along its own path at even spacing, then swayed
/// sideways by a wave that grows toward the tail.
fn shape(koi: &Koi, t: f32, w: f32, h: f32, scale: f32) -> Shape {
    let length = koi.length * scale;
    let spacing = length / (SPINE - 1) as f32;
    let mut spine = vec![koi.head(t, w, h)];
    let mut prev = spine[0];
    let mut tau = 0.0;
    while spine.len() < SPINE && tau < 30.0 {
        tau += 0.02;
        let q = koi.head(t - tau, w, h);
        if len(sub(q, prev)) >= spacing {
            spine.push(q);
            prev = q;
        }
    }
    while spine.len() < SPINE {
        let last = *spine.last().unwrap();
        spine.push(add(last, (-spacing, 0.0)));
    }
    let toward_head = |s: &[P], i: usize| unit(sub(s[i.saturating_sub(1)], s[(i + 1).min(SPINE - 1)]));
    let straight: Vec<P> = (0..SPINE).map(|i| toward_head(&spine, i)).collect();
    let phase = koi.px * 3.0;
    for i in 0..SPINE {
        let f = i as f32 / (SPINE - 1) as f32;
        let sway = 0.055 * length * f.powf(1.5) * (t * 3.1 - f * 3.4 + phase).sin();
        spine[i] = add(spine[i], mul(normal(straight[i]), sway));
    }
    let dir = (0..SPINE).map(|i| toward_head(&spine, i)).collect();
    Shape { spine, dir, widest: 0.115 * length, length }
}

/// The point on the spine at `s` (0..1), with its direction and the body half-width there.
fn along(sh: &Shape, s: f32) -> (P, P, f32) {
    let f = s.clamp(0.0, 1.0) * (SPINE - 1) as f32;
    let i = (f.floor() as usize).min(SPINE - 2);
    let k = f - i as f32;
    let pos = add(mul(sh.spine[i], 1.0 - k), mul(sh.spine[i + 1], k));
    let dir = unit(add(mul(sh.dir[i], 1.0 - k), mul(sh.dir[i + 1], k)));
    (pos, dir, profile(s) * sh.widest)
}

fn body_outline(sh: &Shape) -> Vec<P> {
    let mut left = Vec::with_capacity(SPINE);
    let mut right = Vec::with_capacity(SPINE);
    for i in 0..SPINE {
        let s = i as f32 / (SPINE - 1) as f32;
        let w = profile(s) * sh.widest;
        let n = normal(sh.dir[i]);
        left.push(add(sh.spine[i], mul(n, w)));
        right.push(sub(sh.spine[i], mul(n, w)));
    }
    let mut out = vec![add(sh.spine[0], mul(sh.dir[0], 0.4 * sh.widest))];
    out.extend(left);
    out.extend(right.into_iter().rev());
    out
}

fn tail_outline(sh: &Shape, t: f32, phase: f32) -> Vec<P> {
    let end = sh.spine[SPINE - 1];
    let d = sh.dir[SPINE - 1];
    let n = normal(d);
    let swing = 0.35 * (t * 3.1 - 3.4 + phase - 0.6).sin();
    let reach = 0.31 * sh.length;
    let root = profile(1.0) * sh.widest;
    let at = |angle: f32, k: f32| add(end, mul(rot(d, swing + angle), reach * k));
    vec![add(end, mul(n, root)), at(-0.45, 0.8), at(-0.8, 1.0), at(0.0, 0.58), at(0.8, 1.0), at(0.45, 0.8), sub(end, mul(n, root))]
}

fn pectoral(sh: &Shape, side: f32, t: f32, phase: f32) -> Vec<P> {
    let (a, d, w) = along(sh, 0.17);
    let (b, _, _) = along(sh, 0.27);
    let n = mul(normal(d), side);
    let flap = 0.75 + 0.25 * (t * 2.3 + phase + if side > 0.0 { 0.0 } else { 1.2 }).sin();
    let tip = add(add(a, mul(n, w + 0.5 * sh.widest * flap)), mul(d, -0.42 * sh.widest));
    let mid = add(add(a, mul(n, w + 0.3 * sh.widest * flap)), mul(d, 0.0));
    vec![add(a, mul(n, w * 0.9)), mid, tip, add(b, mul(n, profile(0.27) * sh.widest * 0.9))]
}

fn patch_outline(sh: &Shape, patch: &Patch) -> Vec<P> {
    let (pos, d, w) = along(sh, patch.s);
    let center = add(pos, mul(normal(d), patch.off * w));
    let room = w * (1.0 - patch.off.abs()) * 0.92;
    let b = (patch.rb * sh.widest).min(room).max(1.0);
    let a = (patch.ra * sh.length).max(b * 0.8);
    ellipse(center, d, a, b, 18)
}

fn pond(r: &mut Raster, t: f32, w: f32, h: f32) {
    let scale = scale_for(w, h);
    // Drifting patches of light.
    let blobs: Vec<(P, f32)> = (0..5u32)
        .map(|k| {
            let kf = k as f32;
            let centre = (w * (0.15 + 0.7 * noise(k, 1)) + (t * 0.04 + kf).sin() * 60.0, h * (0.15 + 0.7 * noise(k, 2)) + (t * 0.035 + kf * 2.0).cos() * 40.0);
            (centre, (260.0 + 140.0 * noise(k, 3)) * scale)
        })
        .collect();
    for y in 0..r.rows {
        for x in 0..r.cols {
            let (px, py) = ((x as f32 + 0.5) * r.cw, (y as f32 + 0.5) * r.ch);
            let depth = (0.4 * px / w + 0.6 * py / h).clamp(0.0, 1.0);
            let wave = 0.5 + 0.5 * (x as f32 * 0.13 + t * 0.55 + 1.7 * (y as f32 * 0.21 - t * 0.3).sin()).sin();
            // A little per-cell grain so the swell does not read as ruled lines.
            let grain = noise(x as u32, y as u32 + 5000);
            let v = 0.65 * wave + 0.35 * grain;
            let light: f32 = blobs.iter().map(|(c, rad)| (1.0 - (px - c.0).hypot(py - c.1) / rad).max(0.0).powi(2)).sum();
            let base = mix(0x2fa8f0, 0x0f64a0, depth);
            let colour = mix(base, 0x9fe0ff, 0.3 * wave + 0.5 * light.min(1.0));
            let glyph = if v > 0.8 {
                '~'
            } else if v > 0.62 {
                '-'
            } else if v > 0.45 {
                '.'
            } else if v > 0.22 {
                ','
            } else {
                ' '
            };
            r.put(x, y, Some(glyph), col(colour, 1.0));
        }
    }
    // Ripples.
    for k in 0..6u32 {
        let period = 6.5 + k as f32 * 0.9;
        let cycle = t / period + noise(k, 9);
        let (n, phase) = (cycle.floor() as u32, cycle.fract());
        let centre = (w * (0.1 + 0.8 * noise(k, n * 2 + 11)), h * (0.1 + 0.8 * noise(k, n * 2 + 12)));
        let fade = (1.0 - phase).powf(1.4);
        for ring in 0..3 {
            let radius = (phase * 130.0 - ring as f32 * 16.0) * scale;
            if radius > 1.0 {
                r.ring(centre, radius, Some(if ring == 0 { 'o' } else { '.' }), col(0xe6f6ff, 0.55 * fade));
            }
        }
    }
    // Shadows first, so every fish is drawn over every shadow.
    let shapes: Vec<Shape> = KOI.iter().map(|k| shape(k, t, w, h, scale)).collect();
    let offset = (12.0 * scale, 18.0 * scale);
    for sh in &shapes {
        let moved = |ps: Vec<P>| ps.into_iter().map(|p| add(p, offset)).collect::<Vec<_>>();
        r.poly(&moved(body_outline(sh)), None, col(0x010d1a, 0.55));
        r.poly(&moved(tail_outline(sh, t, 0.0)), None, col(0x010d1a, 0.3));
    }
    for (koi, sh) in KOI.iter().zip(&shapes) {
        let phase = koi.px * 3.0;
        r.poly(&tail_outline(sh, t, phase), Some(';'), col(koi.fin, 0.95));
        r.poly(&pectoral(sh, 1.0, t, phase), Some(':'), col(koi.fin, 0.9));
        r.poly(&pectoral(sh, -1.0, t, phase), Some(':'), col(koi.fin, 0.9));
        r.poly(&body_outline(sh), Some('#'), col(koi.base, 1.0));
        for patch in koi.patches {
            r.poly(&patch_outline(sh, patch), Some('@'), col(patch.color, 1.0));
        }
        let (eye, d, wd) = along(sh, 0.085);
        let n = normal(d);
        for side in [1.0, -1.0] {
            r.disc(add(eye, mul(n, side * wd * 0.62)), 0.012 * sh.length, Some('o'), col(0x0a0a10, 1.0));
        }
    }
    // Lily pads float above the fish.
    for k in 0..8u32 {
        let kf = k as f32;
        let centre = (w * (0.08 + 0.84 * noise(k, 21)) + (t * 0.05 + kf).sin() * 9.0, h * (0.1 + 0.8 * noise(k, 22)) + (t * 0.04 + kf * 1.7).cos() * 7.0);
        let radius = (26.0 + 22.0 * noise(k, 23)) * scale;
        let turn = noise(k, 24) * TAU + t * 0.01;
        let pad: Vec<P> = std::iter::once(centre)
            .chain((0..30).map(|j| {
                let a = turn + 0.25 + (TAU - 0.5) * j as f32 / 29.0;
                add(centre, (radius * a.cos(), radius * a.sin()))
            }))
            .collect();
        r.poly(&pad.iter().map(|p| add(*p, (4.0 * scale, 6.0 * scale))).collect::<Vec<_>>(), None, col(0x010d1a, 0.45));
        r.poly(&pad, Some('%'), col(0x2c8a58, 1.0));
        r.disc(add(centre, (radius * 0.18 * (turn + 3.0).cos(), radius * 0.18 * (turn + 3.0).sin())), radius * 0.6, Some('%'), col(0x4cc283, 0.8));
        if k % 3 == 0 {
            for petal in 0..6 {
                let a = petal as f32 * TAU / 6.0 + kf;
                r.disc(add(centre, (radius * 0.34 * a.cos(), radius * 0.34 * a.sin())), radius * 0.16, Some('*'), col(0xf9a8d4, 1.0));
            }
            r.disc(centre, radius * 0.14, Some('@'), col(0xfde047, 1.0));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Aurora

fn aurora(r: &mut Raster, t: f32, w: f32, h: f32) {
    for y in 0..r.rows {
        let k = (y as f32 + 0.5) / r.rows as f32;
        for x in 0..r.cols {
            r.put(x, y, None, col(mix(0x040716, 0x0a2430, k), 1.0));
        }
    }
    for k in 0..130u32 {
        let (x, y) = (w * noise(k, 31), h * 0.75 * noise(k, 32));
        let tw = 0.5 + 0.5 * (t * (0.6 + noise(k, 33)) + noise(k, 34) * TAU).sin();
        let glyph = if tw > 0.8 { '*' } else if tw > 0.45 { '+' } else { '.' };
        r.disc(mul((x, y), 1.0), 0.1, Some(glyph), col(0xdfe9ff, 0.25 + 0.75 * tw));
    }
    let ribbons: [(u32, f32, f32); 4] = [(0x34d399, 0.26, 1.0), (0x22d3ee, 0.33, 0.85), (0xa78bfa, 0.22, 0.9), (0xf472b6, 0.38, 0.7)];
    for (k, (color, base, strength)) in ribbons.iter().enumerate() {
        let kf = k as f32;
        for x in 0..r.cols {
            let xc = (x as f32 + 0.5) * r.cw;
            let u = xc / w;
            let wave = (u * 5.0 + t * 0.16 + kf * 1.3).sin() * 0.06 + (u * 11.0 - t * 0.11 + kf).sin() * 0.025;
            let top = h * (base + wave);
            let height = h * (0.24 + 0.10 * (u * 7.0 + t * 0.22 + kf * 2.0).sin());
            let glow = 0.5 + 0.5 * (u * 9.0 + t * 0.5 + kf * 1.7).sin();
            let peak = strength * (0.3 + 0.7 * glow);
            for y in 0..r.rows {
                let f = ((y as f32 + 0.5) * r.ch - top) / height;
                if !(0.0..1.0).contains(&f) {
                    continue;
                }
                let alpha = peak * (1.0 - f).powf(0.7);
                let glyph = if alpha > 0.55 { '|' } else if alpha > 0.35 { '!' } else if alpha > 0.2 { ':' } else { '.' };
                r.put(x, y, Some(glyph), col(*color, alpha.min(1.0)));
            }
        }
    }
    let hills: Vec<P> = std::iter::once((0.0, h))
        .chain((0..=60).map(|i| (w * i as f32 / 60.0, h * (0.9 + 0.025 * (i as f32 * 0.55).sin() + 0.015 * (i as f32 * 1.4).cos()))))
        .chain(std::iter::once((w, h)))
        .collect();
    r.poly(&hills, Some('^'), col(0x0a1c24, 1.0));
}

// ---------------------------------------------------------------------------------------------
// Fireflies

fn fireflies(r: &mut Raster, t: f32, w: f32, h: f32) {
    let scale = scale_for(w, h);
    for y in 0..r.rows {
        let k = (y as f32 + 0.5) / r.rows as f32;
        for x in 0..r.cols {
            let glyph = match noise(x as u32, y as u32 + 900) {
                v if v < 0.035 => '.',
                v if v < 0.05 => ',',
                _ => ' ',
            };
            r.put(x, y, Some(glyph), col(mix(0x1b4a33, 0x2c7a4f, k), 1.0));
        }
    }
    let colors = [0xd9f99d, 0xfde68a, 0xbef264, 0xfbbf24, 0xa7f3d0, 0x86efac];
    for k in 0..40u32 {
        let kf = k as f32;
        let pos = (
            w * noise(k, 41) + (t * (0.12 + 0.1 * noise(k, 43)) + kf).sin() * 50.0 * scale,
            h * (0.12 + 0.72 * noise(k, 42)) + (t * (0.1 + 0.1 * noise(k, 44)) + kf * 1.3).cos() * 36.0 * scale,
        );
        let blink = ((t * (0.4 + 0.5 * noise(k, 45)) + noise(k, 46) * TAU).sin()).max(0.0).powi(3);
        let color = colors[(k as usize) % colors.len()];
        r.disc(pos, 30.0 * scale, Some('.'), col(color, 0.4 * blink));
        r.disc(pos, 15.0 * scale, Some('o'), col(color, 0.7 * blink));
        r.disc(pos, 6.0 * scale, Some('@'), col(color, 0.25 + 0.75 * blink));
    }
    // Two layers of reeds along the bottom.
    for (layer, (color, tall)) in [(0x2f9a62u32, 0.22f32), (0x1f6b45, 0.14)].into_iter().enumerate() {
        let count = 46;
        for i in 0..count {
            let u = (i as f32 + noise(i, layer as u32 + 50)) / count as f32;
            let base = w * u;
            let height = h * tall * (0.6 + 0.8 * noise(i, layer as u32 + 60));
            let sway = (t * 0.7 + i as f32 * 0.9 + layer as f32).sin() * 0.05 * height + (t * 0.25 + i as f32).sin() * 0.03 * height;
            let tip = (base + sway + (noise(i, 70) - 0.5) * 20.0, h - height);
            let mid = (base + sway * 0.4, h - height * 0.55);
            let half = r.cw * 0.7;
            r.poly(&[(base - half, h), (mid.0 - half * 0.6, mid.1), tip, (mid.0 + half * 0.6, mid.1), (base + half, h)], Some('|'), col(color, 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KOI, P, Raster, SPINE, body_outline, col, is_scene, len, noise, patch_outline, render, scale_for, shape, sub, tail_outline};

    fn inside(poly: &[P], p: P) -> bool {
        let mut inside = false;
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[j]);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    fn area(poly: &[P]) -> f32 {
        let mut sum = 0.0;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            sum += a.0 * b.1 - b.0 * a.1;
        }
        sum.abs() / 2.0
    }

    #[test]
    fn every_scene_name_is_known_and_unknown_ones_are_not() {
        assert!(is_scene("koi") && is_scene("aurora") && is_scene("fireflies"));
        assert!(!is_scene("plasma") && !is_scene(""));
    }

    #[test]
    fn koi_stay_in_the_pond_and_keep_a_fish_shaped_body() {
        let (w, h) = (1300.0, 840.0);
        for koi in KOI {
            for step in 0..600 {
                let t = step as f32 * 0.5;
                let head = koi.head(t, w, h);
                assert!(head.0 > 0.02 * w && head.0 < 0.98 * w && head.1 > 0.02 * h && head.1 < 0.98 * h, "left the pond at t={t}: {head:?}");
            }
            for t in (0..900).map(|i| i as f32 * 0.7) {
                let sh = shape(koi, t, w, h, scale_for(w, h));
                let ratio = len(sub(sh.spine[0], sh.spine[SPINE - 1])) / sh.length;
                assert!(ratio > 0.55 && ratio < 1.15, "spine length ratio {ratio}");
                let body = body_outline(&sh);
                assert!(area(&body) > 0.08 * sh.length * sh.length * 0.5, "body too thin");
                assert!(area(&tail_outline(&sh, t, 0.0)) > 1.0);
            }
        }
    }

    #[test]
    fn patches_stay_on_the_fish() {
        let (w, h) = (1300.0, 840.0);
        for koi in KOI {
            for t in [0.0, 7.0, 31.0, 77.7, 140.0] {
                let sh = shape(koi, t, w, h, scale_for(w, h));
                let body = body_outline(&sh);
                for patch in koi.patches {
                    let outline = patch_outline(&sh, patch);
                    let inside_count = outline.iter().filter(|p| inside(&body, **p)).count();
                    assert!(inside_count * 100 >= outline.len() * 80, "patch at s={} mostly off the body at t={t}", patch.s);
                }
            }
        }
    }

    #[test]
    fn noise_is_stable_and_spread_out() {
        assert_eq!(noise(3, 4), noise(3, 4));
        let values: Vec<f32> = (0..200).map(|k| noise(k, 7)).collect();
        assert!(values.iter().all(|v| (0.0..=1.0).contains(v)));
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        assert!((0.35..0.65).contains(&mean), "mean {mean}");
    }

    #[test]
    fn polygon_fill_covers_exactly_the_cells_whose_centres_it_contains() {
        let mut r = Raster::new(10, 6, 8.0, 16.0);
        // x 8..40 covers cell centres 12, 20, 28, 36 (cells 1..=4); y 16..64 covers centres 24, 40, 56 (rows 1..=3).
        r.poly(&[(8.0, 16.0), (40.0, 16.0), (40.0, 64.0), (8.0, 64.0)], Some('#'), col(0xff0000, 1.0));
        let grid = r.finish();
        let filled: Vec<(usize, usize)> = (0..6).flat_map(|y| (0..10).map(move |x| (x, y))).filter(|&(x, y)| grid[y][x].0 == '#').collect();
        assert_eq!(filled.len(), 12);
        assert!(filled.iter().all(|&(x, y)| (1..=4).contains(&x) && (1..=3).contains(&y)));
        assert_eq!(grid[1][1].1, 0xff0000);
        assert_eq!(grid[0][0].0, ' ');
    }

    #[test]
    fn faint_paint_tints_without_replacing_the_glyph_and_small_discs_still_show() {
        let mut r = Raster::new(4, 2, 8.0, 16.0);
        r.put(0, 0, Some('~'), col(0x000000, 1.0));
        r.put(0, 0, Some('#'), col(0xffffff, 0.05));
        r.disc((20.0, 8.0), 0.1, Some('o'), col(0x00ff00, 1.0));
        let grid = r.finish();
        assert_eq!(grid[0][0].0, '~');
        assert!(grid[0][0].1 > 0 && grid[0][0].1 < 0x202020, "tinted only slightly: {:06x}", grid[0][0].1);
        assert_eq!(grid[0][2], ('o', 0x00ff00));
    }

    #[test]
    fn every_scene_fills_the_grid_and_the_pond_shows_several_colours_of_fish() {
        for (name, _) in crate::scene::SCENES {
            let grid = render(name, 12.3, 120, 40, 8.0, 16.0);
            assert_eq!((grid.len(), grid[0].len()), (40, 120), "{name}");
            assert!(grid.iter().flatten().any(|(g, _)| *g != ' '), "{name} drew nothing");
        }
        let grid = render("koi", 12.3, 160, 50, 8.0, 16.0);
        let mut fish: Vec<u32> = grid.iter().flatten().filter(|(g, _)| matches!(g, '#' | '@')).map(|(_, c)| *c).collect();
        fish.sort_unstable();
        fish.dedup();
        assert!(fish.len() >= 4, "expected white, red, black and orange fish, found {} colours", fish.len());
    }
}
