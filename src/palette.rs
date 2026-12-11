//! Ctrl+K: one box to run any app action, jump to a chat, or start a slash command.

extern crate gpui_kit as gpui;
use gpui_kit::component::{
    Sizable as _, WindowExt as _, h_flex,
    input::{Input, InputEvent, InputState, MoveDown, MoveUp},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{sessions::SessionMeta, theme::Palette, workspace::Workspace};

#[derive(Clone)]
pub enum PaletteAction {
    NewChat,
    Settings,
    CloseChat,
    Branches,
    Connections,
    Usage,
    Activity,
    Find,
    Backdrop,
    Open(SessionMeta),
    /// Put `/name ` in the composer.
    Slash(String),
}

#[derive(Clone)]
pub struct Entry {
    pub label: String,
    pub hint: String,
    pub action: PaletteAction,
}

const SHOWN: usize = 10;

/// Entries whose label or hint contains every word of `query`, in their given order.
pub fn filter<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    entries
        .iter()
        .filter(|e| {
            let hay = format!("{} {}", e.label, e.hint).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .take(SHOWN)
        .collect()
}

pub fn open(workspace: Entity<Workspace>, entries: Vec<Entry>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| PaletteView::new(workspace, entries, window, cx));
    let focus = view.read(cx).query.clone();
    // The builder runs again whenever the dialog layer is rebuilt, including while it fades out; focus the box
    // only the first time, or closing it would pull the focus back into a dialog that is going away.
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            let handle = focus.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        dialog.title("Commands").w(px(560.)).child(view.clone())
    });
}

struct PaletteView {
    workspace: Entity<Workspace>,
    entries: Vec<Entry>,
    query: Entity<InputState>,
    selected: usize,
    _sub: Subscription,
}

impl PaletteView {
    fn new(workspace: Entity<Workspace>, entries: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Type a command, a chat title, or /skill"));
        let _sub = cx.subscribe_in(&query, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.selected = 0;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.run(window, cx),
            _ => {}
        });
        Self { workspace, entries, query, selected: 0, _sub }
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().to_string();
        let Some(entry) = filter(&self.entries, &query).get(self.selected).map(|e| (*e).clone()) else { return };
        window.close_dialog(cx);
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| workspace.update(cx, |w, cx| w.run_palette(entry.action, window, cx)));
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().to_string();
        let n = filter(&self.entries, &query).len() as isize;
        if n > 0 {
            self.selected = (self.selected as isize + delta).rem_euclid(n) as usize;
            cx.notify();
        }
    }
}

impl Render for PaletteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let query = self.query.read(cx).value().to_string();
        let rows: Vec<Entry> = filter(&self.entries, &query).into_iter().cloned().collect();
        v_flex()
            .gap_2()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .child(Input::new(&self.query).small())
            .child(v_flex().gap_0p5().children(rows.iter().enumerate().map(|(i, entry)| {
                h_flex()
                    .id(SharedString::from(format!("palette-{i}")))
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .justify_between()
                    .when(i == self.selected, |d| d.bg(p.surface_hi))
                    .hover(|s| s.bg(p.surface))
                    .child(div().flex_1().min_w_0().truncate().text_sm().text_color(p.text).child(entry.label.clone()))
                    .child(div().flex_shrink_0().text_xs().text_color(p.muted).child(entry.hint.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = i;
                        this.run(window, cx);
                    }))
            })))
            .when(rows.is_empty(), |d| d.child(div().text_sm().text_color(p.muted).child("Nothing matches.")))
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, PaletteAction, filter};

    fn entry(label: &str, hint: &str) -> Entry {
        Entry { label: label.into(), hint: hint.into(), action: PaletteAction::NewChat }
    }

    #[test]
    fn every_word_must_match_label_or_hint_in_any_order() {
        let entries = vec![entry("New chat", "Ctrl+N"), entry("Open settings", "Ctrl+,"), entry("Fix the importer", "omp-ui")];
        let labels = |q: &str| filter(&entries, q).into_iter().map(|e| e.label.as_str()).collect::<Vec<_>>();
        assert_eq!(labels(""), ["New chat", "Open settings", "Fix the importer"]);
        assert_eq!(labels("CHAT new"), ["New chat"]);
        assert_eq!(labels("omp importer"), ["Fix the importer"]);
        assert!(labels("zzz").is_empty());
    }
}
