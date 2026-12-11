//! Ready-made looks: a palette plus an animated scene, applied in one click from Settings.

use crate::config::{Backdrop, Config};

pub struct Preset {
    pub name: &'static str,
    pub accent: &'static str,
    pub background: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub scene: &'static str,
    /// Lower than the default so the scene shows through the chat.
    pub panel_opacity: f32,
    pub backdrop_fade: f32,
}

pub const PRESETS: &[Preset] = &[
    Preset { name: "Koi pond", accent: "#ff9a62", background: "#05192b", text: "#e6f1f8", muted: "#8aa7bd", scene: "koi", panel_opacity: 0.7, backdrop_fade: 0.25 },
    Preset { name: "Aurora", accent: "#5eead4", background: "#060a18", text: "#e8eef7", muted: "#8a94ad", scene: "aurora", panel_opacity: 0.72, backdrop_fade: 0.25 },
    Preset { name: "Fireflies", accent: "#bef264", background: "#08120d", text: "#e7efe6", muted: "#8da393", scene: "fireflies", panel_opacity: 0.72, backdrop_fade: 0.25 },
];

impl Preset {
    /// Replaces the colours, panel opacity, fade and backdrop; fonts, layout and behaviour stay as they are.
    pub fn apply(&self, config: &mut Config) {
        config.accent = self.accent.into();
        config.background = self.background.into();
        config.text = self.text.into();
        config.muted = self.muted.into();
        config.panel_opacity = self.panel_opacity;
        config.backdrop_fade = self.backdrop_fade;
        config.backdrop = Backdrop::Scene { scene: self.scene.into(), opacity: 1.0, fps: 12.0, cell_px: 14.0 };
    }

    /// Whether `config` currently shows this preset.
    pub fn is_active(&self, config: &Config) -> bool {
        config.accent == self.accent
            && config.background == self.background
            && matches!(&config.backdrop, Backdrop::Scene { scene, .. } if scene == self.scene)
    }
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::themes::PRESETS;

    #[test]
    fn every_preset_produces_a_valid_config_and_is_recognised_afterwards() {
        for preset in PRESETS {
            let mut config = Config { font: Some("Inter".into()), content_width: 900.0, ..Config::default() };
            preset.apply(&mut config);
            config.validate().unwrap_or_else(|e| panic!("{}: {e}", preset.name));
            assert!(preset.is_active(&config));
            assert_eq!((config.font.as_deref(), config.content_width), (Some("Inter"), 900.0), "{} must leave fonts and layout alone", preset.name);
            for other in PRESETS.iter().filter(|o| o.name != preset.name) {
                assert!(!other.is_active(&config));
            }
        }
    }
}
