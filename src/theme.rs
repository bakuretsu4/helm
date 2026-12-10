extern crate gpui_kit as gpui;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

use crate::config::{Config, parse_hex};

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
    let accent = hex(parse_hex(&config.accent).unwrap_or(0xa78bfa), 1.0);
    // On a light background cards get darker instead of lighter, and borders turn dark.
    let light = bg.l > 0.5;
    let lift = |amount: f32| Hsla { l: (if light { bg.l - amount } else { bg.l + amount }).clamp(0.0, 1.0), ..bg };
    let palette = Palette {
        bg,
        surface: Hsla { a: config.panel_opacity, ..lift(0.03) },
        surface_hi: Hsla { a: (config.panel_opacity + 0.15).min(1.0), ..lift(0.07) },
        border: hex(if light { 0x000000 } else { 0xffffff }, 0.1),
        text: hex(parse_hex(&config.text).unwrap_or(0xe8e8ec), 1.0),
        muted: hex(parse_hex(&config.muted).unwrap_or(0x8c8c98), 1.0),
        accent,
        danger: hex(0xf87171, 1.0),
        ok: hex(0x4ade80, 1.0),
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
    colors.button_primary_foreground = hex(0x0c0c0f, 1.0);
    theme.tokens = theme.colors.into();
}
