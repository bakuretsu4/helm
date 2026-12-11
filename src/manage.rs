//! The sheet behind a sidebar row's "⋯": rename, pin and delete one chat.

extern crate gpui_kit as gpui;
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{sessions::SessionMeta, theme::Palette, workspace::Workspace};

pub fn open(workspace: Entity<Workspace>, meta: SessionMeta, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| ManageView::new(workspace, meta, window, cx));
    window.open_sheet(cx, move |sheet, _, _| sheet.title("Chat").size(px(420.)).resizable(false).child(view.clone()));
}

struct ManageView {
    workspace: Entity<Workspace>,
    meta: SessionMeta,
    name: Entity<InputState>,
    delete_armed: bool,
    _sub: Subscription,
}

impl ManageView {
    fn new(workspace: Entity<Workspace>, meta: SessionMeta, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(meta.title.clone()));
        let _sub = cx.subscribe_in(&name, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_name(window, cx);
            }
        });
        Self { workspace, meta, name, delete_armed: false, _sub }
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() || name == self.meta.title {
            return;
        }
        let meta = self.meta.clone();
        self.workspace.update(cx, |w, cx| w.rename_session(meta, name, window, cx));
        window.close_sheet(cx);
    }
}

impl Render for ManageView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let pinned = self.workspace.read(cx).is_pinned(&self.meta.id);
        let id = self.meta.id.clone();
        v_flex()
            .size_full()
            .px_4()
            .gap_3()
            .child(div().text_xs().text_color(p.muted).child(crate::sessions::project_label(&self.meta.cwd)))
            .child(Input::new(&self.name).small())
            .child(
                h_flex()
                    .gap_2()
                    .child(Button::new("manage-save").small().primary().label("Rename").on_click(cx.listener(|this, _, window, cx| this.save_name(window, cx))))
                    .child(Button::new("manage-pin").small().outline().label(if pinned { "Unpin" } else { "Pin to top" }).on_click(cx.listener(move |this, _, window, cx| {
                        let id = id.clone();
                        this.workspace.update(cx, |w, cx| w.toggle_pin(id, cx));
                        window.close_sheet(cx);
                    }))),
            )
            .when(self.workspace.read(cx).is_open(&self.meta.path, cx), |d| {
                d.child(
                    v_flex()
                        .gap_1()
                        .child(div().text_xs().text_color(p.muted).child("This chat is open, with its own omp process using memory."))
                        .child(Button::new("manage-close").small().outline().label("Close chat").on_click(cx.listener(|this, _, window, cx| {
                            let path = this.meta.path.clone();
                            this.workspace.update(cx, |w, cx| w.close_chat_at(&path, window, cx));
                            window.close_sheet(cx);
                        }))),
                )
            })
            .child(
                v_flex()
                    .gap_2()
                    .pt_4()
                    .child(div().text_xs().text_color(p.muted).child("Deleting removes the session file and its artifacts from disk. It cannot be undone."))
                    .child(
                        Button::new("manage-delete")
                            .small()
                            .danger()
                            .outline()
                            .label(if self.delete_armed { "Click again to delete for good" } else { "Delete chat" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.delete_armed {
                                    this.delete_armed = true;
                                    cx.notify();
                                    return;
                                }
                                let meta = this.meta.clone();
                                this.workspace.update(cx, |w, cx| w.delete_session(meta, window, cx));
                                window.close_sheet(cx);
                            })),
                    ),
            )
    }
}
