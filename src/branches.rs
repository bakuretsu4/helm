//! The branch picker: every end of a chat's conversation tree, so an edited or forked-from path can be
//! returned to. Switching is omp's own `navigate_tree`.

extern crate gpui_kit as gpui;
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::*;

use crate::{chat::ChatView, sessions::Branch, theme::Palette};

pub fn open(chat: Entity<ChatView>, window: &mut Window, cx: &mut App) {
    let branches = chat.read(cx).branches();
    let view = cx.new(|_| BranchView { chat, branches });
    window.open_sheet(cx, move |sheet, _, _| sheet.title("Branches").size(px(460.)).resizable(false).child(view.clone()));
}

struct BranchView {
    chat: Entity<ChatView>,
    branches: Vec<Branch>,
}

impl Render for BranchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let note = if self.branches.len() > 1 {
            "Each row is one path through this chat. Switching continues the conversation from there."
        } else {
            "This chat has a single path. Editing an earlier message (the Edit button) or forking creates another."
        };
        v_flex()
            .id("branch-list")
            .size_full()
            .overflow_y_scroll()
            .px_4()
            .pb_6()
            .gap_2()
            .child(div().text_xs().text_color(p.muted).pb_1().child(note))
            .children(self.branches.iter().enumerate().map(|(i, b)| {
                let leaf = b.leaf.clone();
                v_flex()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(if b.current { p.accent } else { p.border })
                    .bg(p.surface)
                    .child(div().text_sm().text_color(p.text).child(b.preview.clone()))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().text_color(p.muted).child(format!("{} messages", b.messages)))
                            .child(if b.current {
                                div().text_xs().text_color(p.accent).child("current").into_any_element()
                            } else {
                                Button::new(SharedString::from(format!("branch-{i}")))
                                    .ghost()
                                    .xsmall()
                                    .label("Switch")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let leaf = leaf.clone();
                                        this.chat.update(cx, |c, cx| c.switch_branch(leaf, window, cx));
                                        window.close_sheet(cx);
                                    }))
                                    .into_any_element()
                            }),
                    )
            }))
    }
}
