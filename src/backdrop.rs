//! Window backdrop: faded image, procedural ASCII animation, or ASCII art loaded
//! from a file. Lives in its own entity so animation ticks redraw only this layer.

use std::time::{Duration, Instant};

extern crate gpui_kit as gpui;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::{Backdrop, Config, expand, parse_hex};

pub struct BackdropView {
    config: Backdrop,
    accent: u32,
    background: u32,
    fade: f32,
    start: Instant,
    /// Frames of a file-based ASCII source.
    frames: Vec<String>,
    _ticker: Option<Task<()>>,
}

const RAMP: &[u8] = b" .:-=+*#%@";

impl BackdropView {
    pub fn new(config: &Config, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            config: config.backdrop.clone(),
            accent: parse_hex(&config.accent).unwrap_or(0xa78bfa),
            background: parse_hex(&config.background).unwrap_or(0x0c0c0f),
            fade: config.backdrop_fade,
            start: Instant::now(),
            frames: Vec::new(),
            _ticker: None,
        };
        this.reload(cx);
        this
    }

    /// Re-reads art files, so re-applying an unchanged config picks up edits to the file.
    pub fn apply(&mut self, config: &Config, cx: &mut Context<Self>) {
        self.config = config.backdrop.clone();
        self.accent = parse_hex(&config.accent).unwrap_or(self.accent);
        self.background = parse_hex(&config.background).unwrap_or(self.background);
        self.fade = config.backdrop_fade;
        self.start = Instant::now();
        self.reload(cx);
        cx.notify();
    }

    /// Temporary backdrop for the Ctrl+B cycle; not saved.
    pub fn preview(&mut self, backdrop: Backdrop, cx: &mut Context<Self>) {
        self.config = backdrop;
        self.start = Instant::now();
        self.reload(cx);
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.frames.clear();
        self._ticker = None;
        let (fps, file_source) = match &self.config {
            Backdrop::Ascii { source, fps, .. } => (*fps, (!matches!(source.as_str(), "rain" | "plasma" | "waves" | "stars")).then(|| source.clone())),
            Backdrop::Scene { fps, .. } => (*fps, None),
            _ => return,
        };
        if let Some(source) = file_source {
            let path = expand(&source);
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    self.frames = text.replace("\r\n", "\n").split("\n---\n").map(str::to_owned).collect();
                }
                Err(error) => {
                    self.frames = vec![format!("omp-ui: cannot read backdrop {}: {error}", path.display())];
                }
            }
            if self.frames.len() < 2 {
                return;
            }
        }
        if fps <= 0.0 {
            return;
        }
        let period = Duration::from_secs_f32(1.0 / fps.clamp(1.0, 60.0));
        self._ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(period).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }
}

fn hash(x: u32, y: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h
}

fn grid(kind: &str, t: f32, cols: usize, rows: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(rows);
    for y in 0..rows {
        let mut line = String::with_capacity(cols);
        for x in 0..cols {
            let (fx, fy) = (x as f32, y as f32);
            let ch = match kind {
                "plasma" => {
                    let cx = cols as f32 / 2.0;
                    let cy = rows as f32 / 2.0;
                    let v = (fx * 0.09 + t * 0.8).sin()
                        + (fy * 0.16 - t * 0.6).sin()
                        + ((fx * 0.05 + fy * 0.09) + t * 0.4).sin()
                        + ((fx - cx).hypot((fy - cy) * 2.0) * 0.12 - t).sin();
                    let n = ((v / 4.0 + 1.0) / 2.0).clamp(0.0, 0.999);
                    RAMP[(n * RAMP.len() as f32) as usize] as char
                }
                "rain" => {
                    let h = hash(x as u32, 7);
                    let speed = 4.0 + (h % 9) as f32;
                    let tail = 6.0 + (h % 12) as f32;
                    let span = rows as f32 + tail;
                    let head = (t * speed + (h >> 8) as f32 % span) % span;
                    let d = head - fy;
                    if d < 0.0 || d > tail {
                        ' '
                    } else if d < 1.0 {
                        '#'
                    } else if d < tail * 0.3 {
                        b"01:;|/\\+="[(hash(x as u32, y as u32 + (t * 3.0) as u32) % 9) as usize] as char
                    } else if d < tail * 0.65 {
                        ':'
                    } else {
                        '.'
                    }
                }
                "waves" => {
                    let mut ch = ' ';
                    for k in 0..4 {
                        let base = rows as f32 * (0.3 + 0.18 * k as f32);
                        let wy = base + (fx * (0.06 + 0.01 * k as f32) + t * (0.5 + 0.2 * k as f32)).sin() * 3.0;
                        if (fy - wy).abs() < 0.6 {
                            ch = ['~', '-', '=', '~'][k];
                        }
                    }
                    ch
                }
                _ => {
                    // stars
                    let h = hash(x as u32, y as u32);
                    if h % 61 != 0 {
                        ' '
                    } else {
                        let phase = (h >> 8) as f32 % 6.28;
                        match ((t * 1.5 + phase).sin() * 0.5 + 0.5) * 3.0 {
                            v if v < 0.8 => '.',
                            v if v < 1.8 => '+',
                            _ => '*',
                        }
                    }
                }
            };
            line.push(ch);
        }
        out.push(line);
    }
    out
}

/// One row of a scene as text plus one colour run per stretch of similar colour. Spaces join the run
/// before them, since they draw nothing, which keeps the number of runs small.
fn coloured_runs(row: &[(char, u32)], font: &Font) -> (String, Vec<TextRun>) {
    let mut text = String::with_capacity(row.len());
    let mut runs: Vec<TextRun> = Vec::new();
    for &(ch, colour) in row {
        text.push(ch);
        let colour: Hsla = rgb(colour & 0xF8_F8_F8).into();
        match runs.last_mut() {
            Some(last) if ch == ' ' || last.color == colour => last.len += ch.len_utf8(),
            _ => runs.push(TextRun { len: ch.len_utf8(), font: font.clone(), color: colour, background_color: None, underline: None, strikethrough: None }),
        }
    }
    (text, runs)
}

impl Render for BackdropView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bg: Hsla = rgb(self.background).into();
        let fade_top = Hsla { a: 0.0, ..bg };
        let fade_bottom = Hsla { a: self.fade, ..bg };
        let layer = div().absolute().top_0().left_0().size_full().overflow_hidden();

        let art: AnyElement = match &self.config {
            Backdrop::None => return div().into_any_element(),
            Backdrop::Image { path, opacity } => div()
                .size_full()
                .child(img(expand(path)).size_full().object_fit(ObjectFit::Cover).opacity(*opacity))
                .into_any_element(),
            Backdrop::Scene { scene, opacity, cell_px, .. } => {
                let size = window.viewport_size();
                let font_px = *cell_px * 0.9;
                let cell_w = font_px * 0.6;
                let cols = ((f32::from(size.width) / cell_w) as usize).clamp(10, 400);
                let rows = ((f32::from(size.height) / cell_px) as usize).clamp(5, 200);
                let grid = crate::scene::render(scene, self.start.elapsed().as_secs_f32(), cols, rows, cell_w, *cell_px);
                let font = Font {
                    family: cx.theme().mono_font_family.clone(),
                    features: FontFeatures::default(),
                    fallbacks: None,
                    weight: FontWeight::NORMAL,
                    style: FontStyle::Normal,
                };
                div()
                    .size_full()
                    .opacity(*opacity)
                    .flex()
                    .flex_col()
                    .font_family(font.family.clone())
                    .text_size(px(font_px))
                    .line_height(px(*cell_px))
                    .whitespace_nowrap()
                    .children(grid.iter().map(|row| {
                        let (text, runs) = coloured_runs(row, &font);
                        div().h(px(*cell_px)).child(StyledText::new(text).with_runs(runs))
                    }))
                    .into_any_element()
            }
            Backdrop::Ascii { source, opacity, color, cell_px, .. } => {
                let size = window.viewport_size();
                let font_px = *cell_px * 0.9;
                let cols = ((f32::from(size.width) / (font_px * 0.6)) as usize).clamp(10, 400);
                let rows = ((f32::from(size.height) / cell_px) as usize).clamp(5, 200);
                let t = self.start.elapsed().as_secs_f32();
                let lines: Vec<String> = if self.frames.is_empty() {
                    grid(source, t, cols, rows)
                } else {
                    let fps = if let Backdrop::Ascii { fps, .. } = &self.config { *fps } else { 0.0 };
                    let idx = if fps > 0.0 { (t * fps) as usize % self.frames.len() } else { 0 };
                    self.frames[idx].lines().map(str::to_owned).collect()
                };
                let hex = color.as_deref().and_then(parse_hex).unwrap_or(self.accent);
                let mut fg: Hsla = rgb(hex).into();
                fg.a = *opacity;
                let file_based = !self.frames.is_empty();
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .when(file_based, |d| d.items_center().justify_center())
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(font_px))
                    .line_height(px(*cell_px))
                    .text_color(fg)
                    .whitespace_nowrap()
                    .children(lines.into_iter().map(|line| div().h(px(*cell_px)).child(line)))
                    .into_any_element()
            }
        };

        layer
            .child(art)
            // Fade toward the composer so text stays legible.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(180., linear_color_stop(fade_top, 0.0), linear_color_stop(fade_bottom, 1.0))),
            )
            .into_any_element()
    }
}
