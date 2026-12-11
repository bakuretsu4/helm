//! Small transition helpers. Every helper is a no-op wrapper when the `animations` setting is off.

use std::time::Duration;

extern crate gpui_kit as gpui;
use gpui_kit::*;

use crate::config::Config;

pub fn enabled(cx: &App) -> bool {
    cx.global::<Config>().animations
}

/// Fades `el` in over 220 ms while it settles 8 px up into place. Plays once per `id` (the
/// element must keep the same id from frame to frame).
pub fn rise<E>(el: E, id: impl Into<ElementId>, play: bool, cx: &App) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if !(play && enabled(cx)) {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()), |el, t| {
        el.opacity(t).mt(px((1.0 - t) * 8.0))
    })
    .into_any_element()
}

/// Fade only, 160 ms. For popups and overlays that must not shift layout.
pub fn fade<E>(el: E, id: impl Into<ElementId>, cx: &App) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if !enabled(cx) {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()), |el, t| el.opacity(t))
        .into_any_element()
}

/// Slow breathing for "working" indicators.
pub fn pulse<E>(el: E, id: impl Into<ElementId>, cx: &App) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if !enabled(cx) {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(Duration::from_millis(1400)).repeat().with_easing(pulsating_between(0.35, 1.0)), |el, t| {
        el.opacity(t)
    })
    .into_any_element()
}
