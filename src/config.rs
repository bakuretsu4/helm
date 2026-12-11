//! User-editable appearance settings: `~/.config/omp-ui/config.json`.
//! Missing file or missing keys fall back to defaults. The file is rewritten when
//! the agent changes the appearance through the `ui_set_appearance` tool.

extern crate gpui_kit as gpui;
use std::path::{Path, PathBuf};

use gpui_kit::Global;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::sessions::home;

pub const BUILTIN_ASCII: &[&str] = &["plasma", "rain", "waves", "stars"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Backdrop {
    None,
    /// A picture, faded into the window background.
    Image {
        path: String,
        #[serde(default = "default_image_opacity")]
        opacity: f32,
    },
    /// Procedural or file-based ASCII art.
    Ascii {
        /// `rain`, `plasma`, `waves`, `stars`, or a path to a text file. A file may hold
        /// several frames separated by a line containing only `---`.
        source: String,
        #[serde(default = "default_ascii_opacity")]
        opacity: f32,
        /// Hex colour, `#rrggbb`. Defaults to the accent colour.
        #[serde(default)]
        color: Option<String>,
        /// Frames per second for file-based frames and procedural animation; 0 freezes.
        #[serde(default = "default_fps")]
        fps: f32,
        #[serde(default = "default_cell")]
        cell_px: f32,
    },
    /// A built-in animated vector scene (`koi`, `aurora`, `fireflies`): many colours, not tinted by the theme.
    Scene {
        scene: String,
        #[serde(default = "default_scene_opacity")]
        opacity: f32,
        /// Frames per second; 0 freezes the scene.
        #[serde(default = "default_scene_fps")]
        fps: f32,
        #[serde(default = "default_cell")]
        cell_px: f32,
    },
}

fn default_image_opacity() -> f32 {
    0.16
}
fn default_ascii_opacity() -> f32 {
    0.22
}
fn default_fps() -> f32 {
    12.0
}
fn default_cell() -> f32 {
    14.0
}
fn default_scene_opacity() -> f32 {
    1.0
}
fn default_scene_fps() -> f32 {
    12.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// `#rrggbb`: buttons, links, highlights, default ASCII colour.
    pub accent: String,
    /// `#rrggbb`: window background.
    pub background: String,
    /// `#rrggbb`: main text colour. Default `#e8e8ec`.
    pub text: String,
    /// `#rrggbb`: secondary/muted text colour. Default `#8c8c98`.
    pub muted: String,
    pub font: Option<String>,
    pub mono_font: Option<String>,
    /// Width in px of the transcript and composer column.
    pub content_width: f32,
    /// Width in px of the session sidebar.
    pub sidebar_width: f32,
    /// Width in px of the Activity panel.
    pub activity_width: f32,
    /// 0..1 opacity of cards, composer and bubbles; lower lets the backdrop show through.
    pub panel_opacity: f32,
    /// 0..1 strength of the darkening gradient that keeps text readable over the backdrop.
    pub backdrop_fade: f32,
    pub backdrop: Backdrop,
    /// Fade/slide transitions for messages, menus and dialogs.
    pub animations: bool,
    /// Short LLM recap of where things stand after the chat has been idle.
    pub recap: bool,
    /// Seconds idle after a finished turn before the recap is generated (10..3600).
    pub recap_idle_seconds: u32,
    /// Suggested next messages above the composer after each finished turn.
    pub suggestions: bool,
    /// `@file` and slash-command completion menus in the composer.
    pub autocomplete: bool,
    /// Model (or omp role) for recaps and suggestions, e.g. `smol` or `anthropic/claude-haiku-5-5`.
    pub helper_model: String,
    /// omp's `--approval-mode` for chats started from now on: `always-ask`, `always-ask-cached`, `write` or
    /// `yolo`. Empty keeps whatever omp's own config says.
    pub approval_mode: String,
    /// Turns on omp's speech-to-text (`stt.enabled`) for chats started from now on, which the Dictate button needs.
    pub dictation: bool,
    /// The one-time "enable dictation?" question has been answered.
    pub dictation_asked: bool,
    /// Desktop notification when a chat finishes or needs an answer while Helm is in the background.
    pub notifications: bool,
}

/// Values `approval_mode` accepts besides the empty "use omp's setting".
pub const APPROVAL_MODES: [(&str, &str); 4] = [
    ("always-ask", "Ask before writes and commands"),
    ("always-ask-cached", "Ask, and remember grants"),
    ("write", "Ask before commands only"),
    ("yolo", "Never ask"),
];

impl Default for Config {
    fn default() -> Self {
        Self {
            accent: "#a78bfa".into(),
            background: "#0c0c0f".into(),
            text: "#e8e8ec".into(),
            muted: "#8c8c98".into(),
            font: None,
            mono_font: None,
            content_width: 820.0,
            sidebar_width: 288.0,
            activity_width: 310.0,
            panel_opacity: 0.82,
            backdrop_fade: 0.96,
            backdrop: Backdrop::Ascii { source: "plasma".into(), opacity: 0.18, color: None, fps: 12.0, cell_px: 14.0 },
            animations: true,
            recap: true,
            recap_idle_seconds: 120,
            suggestions: true,
            autocomplete: true,
            helper_model: "smol".into(),
            approval_mode: String::new(),
            dictation: false,
            dictation_asked: false,
            notifications: true,
        }
    }
}

impl Global for Config {}

impl Config {
    pub fn path() -> PathBuf {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".config"))
            .join("omp-ui/config.json")
    }

    /// Where the agent should put ASCII art files.
    pub fn art_dir() -> PathBuf {
        Self::path().parent().map(|p| p.join("art")).unwrap_or_default()
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| match serde_json::from_str(&text) {
                Ok(config) => Some(config),
                Err(error) => {
                    eprintln!("omp-ui: ignoring invalid {}: {error}", Self::path().display());
                    None
                }
            })
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text + "\n")
    }

    /// Applies a partial update. Unknown keys are rejected (the agent is guessing key
    /// names), `backdrop` is replaced as a whole.
    pub fn patched(&self, patch: Map<String, Value>) -> Result<Config, String> {
        let Value::Object(mut merged) = serde_json::to_value(self).map_err(|e| e.to_string())? else {
            return Err("config is not an object".into());
        };
        for (key, value) in patch {
            if !merged.contains_key(&key) {
                let known: Vec<&str> = merged.keys().map(String::as_str).collect();
                return Err(format!("unknown setting `{key}`; known settings: {}", known.join(", ")));
            }
            merged.insert(key, value);
        }
        let config: Config = serde_json::from_value(Value::Object(merged)).map_err(|e| e.to_string())?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [("accent", &self.accent), ("background", &self.background), ("text", &self.text), ("muted", &self.muted)] {
            if parse_hex(value).is_none() {
                return Err(format!("`{name}` must be a #rrggbb colour, got `{value}`"));
            }
        }
        let range = |name: &str, v: f32, lo: f32, hi: f32| {
            if (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("`{name}` must be between {lo} and {hi}, got {v}")) }
        };
        range("content_width", self.content_width, 480.0, 1400.0)?;
        range("sidebar_width", self.sidebar_width, 200.0, 480.0)?;
        range("activity_width", self.activity_width, 240.0, 640.0)?;
        range("panel_opacity", self.panel_opacity, 0.0, 1.0)?;
        range("backdrop_fade", self.backdrop_fade, 0.0, 1.0)?;
        range("recap_idle_seconds", self.recap_idle_seconds as f32, 10.0, 3600.0)?;
        if self.helper_model.trim().is_empty() {
            return Err("`helper_model` must not be empty".into());
        }
        if !self.approval_mode.is_empty() && !APPROVAL_MODES.iter().any(|(value, _)| *value == self.approval_mode) {
            return Err(format!("`approval_mode` must be empty or one of: {}", APPROVAL_MODES.map(|(v, _)| v).join(", ")));
        }
        match &self.backdrop {
            Backdrop::None => {}
            Backdrop::Image { path, opacity } => {
                range("backdrop.opacity", *opacity, 0.0, 1.0)?;
                if !expand(path).is_file() {
                    return Err(format!("backdrop image not found: {path}"));
                }
            }
            Backdrop::Scene { scene, opacity, fps, cell_px } => {
                range("backdrop.opacity", *opacity, 0.0, 1.0)?;
                range("backdrop.cell_px", *cell_px, 6.0, 64.0)?;
                range("backdrop.fps", *fps, 0.0, 60.0)?;
                if !crate::scene::is_scene(scene) {
                    let names: Vec<&str> = crate::scene::SCENES.iter().map(|(n, _)| *n).collect();
                    return Err(format!("backdrop scene `{scene}` is not one of: {}", names.join(", ")));
                }
            }
            Backdrop::Ascii { source, opacity, color, fps, cell_px } => {
                range("backdrop.opacity", *opacity, 0.0, 1.0)?;
                range("backdrop.fps", *fps, 0.0, 30.0)?;
                range("backdrop.cell_px", *cell_px, 6.0, 64.0)?;
                if let Some(c) = color {
                    if parse_hex(c).is_none() {
                        return Err(format!("`backdrop.color` must be #rrggbb, got `{c}`"));
                    }
                }
                if !BUILTIN_ASCII.contains(&source.as_str()) && !expand(source).is_file() {
                    return Err(format!("ASCII backdrop source `{source}` is neither a built-in ({}) nor an existing file", BUILTIN_ASCII.join(", ")));
                }
            }
        }
        Ok(())
    }
}

/// `~/x` -> `$HOME/x`
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => Path::new(path).to_owned(),
    }
}

/// `#rrggbb` / `rrggbb` -> 0xRRGGBB
pub fn parse_hex(s: &str) -> Option<u32> {
    let digits = s.trim().trim_start_matches('#');
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn patch(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn patch_merges_and_rejects_bad_input() {
        let base = Config::default();
        let next = base.patched(patch(json!({"accent": "#38bdf8", "content_width": 700}))).unwrap();
        assert_eq!((next.accent.as_str(), next.content_width, next.background.as_str()), ("#38bdf8", 700.0, "#0c0c0f"));

        assert!(base.patched(patch(json!({"acent": "#fff000"}))).unwrap_err().contains("unknown setting `acent`"));
        assert!(base.patched(patch(json!({"accent": "blue"}))).unwrap_err().contains("#rrggbb"));
        assert!(base.patched(patch(json!({"panel_opacity": 3}))).unwrap_err().contains("panel_opacity"));
        assert!(base.patched(patch(json!({"backdrop": {"kind": "ascii", "source": "/no/such/file.txt"}}))).is_err());
        assert!(base.patched(patch(json!({"backdrop": {"kind": "ascii", "source": "rain", "fps": 8}}))).is_ok());
        assert!(base.patched(patch(json!({"backdrop": {"kind": "none"}}))).is_ok());
    }
}
