extern crate gpui_kit as gpui;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

use crate::config::{Config, parse_hex};

/// The accent as drawn on a light background: the same hue, dark enough that text in it can be read.
/// Dark backgrounds use the configured accent as is.
pub fn accent_for(accent: Hsla, light: bool) -> Hsla {
    if light { Hsla { l: accent.l.min(0.42), ..accent } } else { accent }
}

/// Black or white, whichever reads on `fill`.
pub fn on_color(fill: Hsla) -> Hsla {
    // HSL lightness misjudges saturated yellows and greens; weigh the channels the way the eye does.
    let c: Rgba = fill.into();
    let luminance = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    if luminance > 0.45 { hex(0x0c0c0f, 1.0) } else { hex(0xffffff, 1.0) }
}

/// App colours derived from the config. Components read this directly; the
/// gpui-kit theme is also patched so stock widgets (inputs, markdown) match.
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_hi: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub danger: Hsla,
    pub ok: Hsla,
}

impl Global for Palette {}

pub fn hex(rgb_hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(rgb_hex).into();
    c.a = alpha;
    c
}

pub fn install(config: &Config, cx: &mut App) {
    let bg = hex(parse_hex(&config.background).unwrap_or(0x0c0c0f), 1.0);
    // On a light background cards get darker instead of lighter, and borders turn dark.
    let light = bg.l > 0.5;
    let accent = accent_for(hex(parse_hex(&config.accent).unwrap_or(0xa78bfa), 1.0), light);
    let lift = |amount: f32| Hsla { l: (if light { bg.l - amount } else { bg.l + amount }).clamp(0.0, 1.0), ..bg };
    let palette = Palette {
        bg,
        surface: Hsla { a: config.panel_opacity, ..lift(0.03) },
        surface_hi: Hsla { a: (config.panel_opacity + 0.15).min(1.0), ..lift(0.07) },
        border: hex(if light { 0x000000 } else { 0xffffff }, 0.1),
        text: hex(parse_hex(&config.text).unwrap_or(0xe8e8ec), 1.0),
        muted: hex(parse_hex(&config.muted).unwrap_or(0x8c8c98), 1.0),
        accent,
        danger: hex(if light { 0xc62828 } else { 0xf87171 }, 1.0),
        ok: hex(if light { 0x15803d } else { 0x4ade80 }, 1.0),
    };
    cx.set_global(palette);

    Theme::change(if light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
    let theme = Theme::global_mut(cx);
    if let Some(font) = &config.font {
        theme.font_family = font.clone().into();
    }
    if let Some(font) = &config.mono_font {
        theme.mono_font_family = font.clone().into();
    }
    let colors = &mut theme.colors;
    colors.background = palette.bg;
    colors.foreground = palette.text;
    colors.muted_foreground = palette.muted;
    colors.border = palette.border;
    colors.primary = palette.accent;
    colors.caret = palette.accent;
    colors.button_primary = palette.accent;
    colors.button_primary_hover = Hsla { l: (accent.l + 0.06).min(1.0), ..accent };
    colors.button_primary_active = Hsla { l: (accent.l - 0.06).max(0.0), ..accent };
    colors.button_primary_foreground = on_color(accent);
    theme.tokens = theme.colors.into();
}

#[cfg(test)]
mod tests {
    use super::{accent_for, hex, on_color};

    #[test]
    fn accents_darken_only_on_light_backgrounds_and_buttons_pick_a_readable_label() {
        let pale = hex(0xa78bfa, 1.0);
        assert_eq!(accent_for(pale, false), pale);
        assert!(accent_for(pale, true).l <= 0.42 + 1e-6);
        assert_eq!(accent_for(pale, true).h, pale.h, "same hue");
        let dark = hex(0x1e3a8a, 1.0);
        assert_eq!(accent_for(dark, true), dark, "already dark enough");
        assert!(on_color(hex(0xfbbf24, 1.0)).l < 0.2, "dark text on a yellow button");
        assert!(on_color(hex(0x1e3a8a, 1.0)).l > 0.9, "white text on a dark button");
    }
}
