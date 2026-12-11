use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use crate::{anim, config::Config, diff};
use super::composer::Completion;
use crate::form::{Field as FormField, Form, Node as FormNode, TextEntity};

const WORDMARK: &str = r"
 _   _ _____ _     __  __
| | | | ____| |   |  \/  |
| |_| |  _| | |   | |\/| |
|  _  | |___| |___| |  | |
|_| |_|_____|_____|_|  |_|
";

impl ChatView {
    fn header(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let activity = self.activity_count();
        h_flex()
            .w_full()
            .h(px(44.))
            .px_5()
            .gap_3()
            .items_center()
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.border)
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child(self.title.clone()))
            .child(
                div()
                    .text_xs()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .bg(p.surface_hi)
                    .text_color(p.muted)
                    .child(sessions::project_label(&self.cwd.to_string_lossy())),
            )
            .when(self.streaming, |d| d.child(anim::pulse(div().text_xs().text_color(p.accent).child("● working"), "working-dot", cx)))
            .when(self.starting, |d| d.child(div().text_xs().text_color(p.muted).child("starting omp…")))
            .child(div().flex_1())
            .child(
                Button::new("activity-toggle")
                    .ghost()
                    .xsmall()
                    .label(if activity > 0 { format!("Activity · {activity}") } else { "Activity".into() })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.activity_open = !this.activity_open;
                        this.activity_touched = true;
                        if this.activity_open {
                            this.refresh_stats(cx);
                        }
                        cx.notify();
                    })),
            )
    }

    /// Rewind and fork buttons under a message, shown while the pointer is over it.
    fn branch_actions(&self, ix: usize, item: &VItem, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (user, text) = match item {
            VItem::User { pending, text, .. } if !pending => (true, text.clone()),
            VItem::Assistant { blocks } => {
                let text = blocks
                    .iter()
                    .filter_map(|b| match b {
                        VBlock::Text { text, .. } if !text.is_empty() => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                if text.is_empty() {
                    return None;
                }
                (false, text)
            }
            _ => return None,
        };
        let branch = self.can_branch();
        let group = format!("msg-{ix}");
        let copied = self.copied == Some(ix);
        let row = h_flex().gap_1().mt_1().invisible().group_hover(group, |s| s.visible()).when(user, |d| d.justify_end());
        Some(
            row.child(Button::new(SharedString::from(format!("copy-{ix}"))).ghost().xsmall().label(if copied { "Copied" } else { "Copy" }).on_click(
                cx.listener(move |this, _, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    this.copied = Some(ix);
                    cx.notify();
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.copied == Some(ix) {
                                this.copied = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }),
            ))
            .when(branch && user, |d| {
                d.child(Button::new(SharedString::from(format!("rewind-{ix}"))).ghost().xsmall().label("Edit").on_click(
                    cx.listener(move |this, _, window, cx| this.rewind_to(ix, window, cx)),
                ))
            })
            .when(branch, |d| {
                d.child(Button::new(SharedString::from(format!("fork-{ix}"))).ghost().xsmall().label("Fork").on_click(
                    cx.listener(move |this, _, window, cx| this.fork_from(ix, window, cx)),
                ))
            })
            .into_any_element(),
        )
    }

    fn render_item(&self, ix: usize, item: &VItem, p: Palette, mono: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let last_live = self.live == Some(ix);
        match item {
            VItem::User { text, images, thumbs, pending } => h_flex()
                .w_full()
                .justify_end()
                .child(
                    v_flex()
                        .max_w(px(640.))
                        .px_4()
                        .py_2p5()
                        .gap_2()
                        .rounded_2xl()
                        .bg(p.surface_hi)
                        .text_color(if *pending { p.muted } else { p.text })
                        .text_sm()
                        .when(!thumbs.is_empty(), |d| {
                            d.child(h_flex().flex_wrap().gap_2().children(thumbs.iter().map(|t| {
                                img(t.clone()).w(px(96.)).h(px(72.)).rounded_lg().object_fit(ObjectFit::Cover)
                            })))
                        })
                        .when(thumbs.is_empty() && *images > 0, |d| d.child(div().text_xs().text_color(p.muted).child(format!("{images} image(s)"))))
                        .child(text.clone()),
                )
                .into_any_element(),
            VItem::Side(card) => self.render_side(ix, card, p, cx),
            VItem::Recap { text, label } => v_flex()
                .w_full()
                .gap_1()
                .pl_3()
                .border_l_2()
                .border_color(p.accent)
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.accent).child(label.clone()))
                .child(div().text_sm().text_color(p.muted).child(text.clone()))
                .into_any_element(),
            VItem::Notice { text, error } => div()
                .w_full()
                .text_xs()
                .text_color(if *error { p.danger } else { p.muted })
                .child(text.clone())
                .into_any_element(),
            VItem::Assistant { blocks } => v_flex()
                .w_full()
                .gap_3()
                .children(blocks.iter().enumerate().map(|(bi, block)| match block {
                    VBlock::Text { state, .. } => div()
                        .w_full()
                        .text_sm()
                        .text_color(p.text)
                        .child(TextView::new(state).selectable(true).stream_fade(last_live && self.streaming).code_block_actions(|block, _, _| {
                            let code = block.code();
                            let mut hasher = std::collections::hash_map::DefaultHasher::new();
                            std::hash::Hash::hash(&code.as_ref(), &mut hasher);
                            Button::new(SharedString::from(format!("code-copy-{}", std::hash::Hasher::finish(&hasher))))
                                .ghost()
                                .xsmall()
                                .label("Copy")
                                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(code.to_string())))
                        }))
                        .into_any_element(),
                    VBlock::Thinking(text) => {
                        let key = format!("think-{ix}-{bi}");
                        let open = self.expanded.contains(&key);
                        let k = key.clone();
                        v_flex()
                            .id(SharedString::from(key))
                            .gap_1()
                            .child(
                                div()
                                    .cursor_pointer()
                                    .text_xs()
                                    .italic()
                                    .text_color(p.muted)
                                    .child(format!("{} Thinking", if open { "▾" } else { "▸" }))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                        if !this.expanded.remove(&k) {
                                            this.expanded.insert(k.clone());
                                        }
                                        cx.notify();
                                    })),
                            )
                            .when(open, |d| {
                                d.child(div().pl_3().border_l_1().border_color(p.border).text_xs().text_color(p.muted).child(text.clone()))
                            })
                            .into_any_element()
                    }
                    VBlock::Tool(tool) => self.render_tool(tool, p, mono.clone(), cx),
                }))
                .into_any_element(),
        }
    }

    fn render_tool(&self, tool: &ToolBlock, p: Palette, mono: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let key = format!("tool-{}", tool.id);
        let open = self.expanded.contains(&key);
        let k = key.clone();
        let glyph = match tool.name.as_str() {
            "bash" => "$",
            "read" => "◧",
            "write" | "edit" => "✎",
            "grep" | "find" | "glob" | "search" => "⌕",
            "task" => "⛭",
            "web_search" | "browser" => "◎",
            _ => "◆",
        };
        let (status, status_color) = if tool.running {
            ("running", p.accent)
        } else if tool.is_error {
            ("failed", p.danger)
        } else {
            ("done", p.ok)
        };
        let args_text = if tool.args.is_null() { String::new() } else { serde_json::to_string_pretty(&tool.args).unwrap_or_default() };
        let rows = tool_diff_rows(tool);
        let (adds, dels) = diff::stats(&rows);
        let file = tool_path(tool);
        v_flex()
            .id(SharedString::from(key))
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        if !this.expanded.remove(&k) {
                            this.expanded.insert(k.clone());
                        }
                        cx.notify();
                    }))
                    .child(div().w(px(14.)).text_color(p.muted).child(glyph))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(tool.name.clone()))
                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(p.muted).child(tool_summary(tool)))
                    .when(adds + dels > 0, |d| {
                        d.child(
                            h_flex()
                                .gap_1p5()
                                .text_xs()
                                .child(div().text_color(p.ok).child(format!("+{adds}")))
                                .child(div().text_color(p.danger).child(format!("−{dels}"))),
                        )
                    })
                    .child({
                        let status = div().text_xs().text_color(status_color).child(status);
                        if tool.running { anim::pulse(status, format!("tool-run-{}", tool.id), cx) } else { status.into_any_element() }
                    }),
            )
            .when(open, |d| {
                d.child(anim::fade(
                    v_flex()
                        .px_3()
                        .pb_2()
                        .gap_2()
                        .font_family(mono)
                        .text_xs()
                        .when(!rows.is_empty(), |d| d.child(render_diff(&rows, file.as_deref(), &tool.id, p)))
                        .when(rows.is_empty() && !args_text.is_empty(), |d| {
                            d.child(div().max_h(px(180.)).overflow_hidden().text_color(p.muted).child(args_text))
                        })
                        .when_some(tool.result.clone().filter(|_| rows.is_empty() || tool.is_error), |d, result| {
                            d.child(
                                div()
                                    .max_h(px(280.))
                                    .overflow_hidden()
                                    .text_color(if tool.is_error { p.danger } else { p.text })
                                    .child(result),
                            )
                        }),
                    format!("tool-body-{}", tool.id),
                    cx,
                ))
            })
            .into_any_element()
    }

    fn render_dialog(&self, dialog: &Dialog, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let panel = || v_flex().w_full().gap_2().p_3().rounded_xl().border_1().border_color(p.accent).bg(p.surface_hi);
        match dialog {
            Dialog::Select { id, title, options, details } => panel()
                .child(div().text_sm().text_color(p.text).child(title.clone()))
                .child(h_flex().flex_wrap().gap_2().children(options.iter().enumerate().map(|(i, label)| {
                    let id = id.clone();
                    let value = label.clone();
                    let mut b = Button::new(SharedString::from(format!("sel-{}-{i}", id))).small().label(label.clone());
                    b = if i == 0 { b.primary() } else { b.outline() };
                    let _ = details.get(i);
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.answer_value(&id, value.clone());
                        cx.notify();
                    }))
                })))
                .into_any_element(),
            Dialog::Confirm { id, title, message } => {
                let (a, b) = (id.clone(), id.clone());
                panel()
                    .child(div().text_sm().text_color(p.text).child(title.clone()))
                    .child(div().text_xs().text_color(p.muted).child(message.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Button::new("confirm-yes").small().primary().label("Yes").on_click(cx.listener(move |this, _, _, cx| {
                                this.answer_confirm(&a, true);
                                cx.notify();
                            })))
                            .child(Button::new("confirm-no").small().outline().label("No").on_click(cx.listener(move |this, _, _, cx| {
                                this.answer_confirm(&b, false);
                                cx.notify();
                            }))),
                    )
                    .into_any_element()
            }
            Dialog::Input { id, title, input } => {
                let (a, b) = (id.clone(), id.clone());
                let input_a = input.clone();
                panel()
                    .child(div().text_sm().text_color(p.text).child(title.clone()))
                    .child(Input::new(input))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Button::new("input-ok").small().primary().label("Submit").on_click(cx.listener(move |this, _, _, cx| {
                                let value = input_a.read(cx).value().to_string();
                                this.answer_value(&a, value);
                                cx.notify();
                            })))
                            .child(Button::new("input-cancel").small().outline().label("Cancel").on_click(cx.listener(move |this, _, _, cx| {
                                this.answer_cancel(&b);
                                cx.notify();
                            }))),
                    )
                    .into_any_element()
            }
            Dialog::Form { id, form, error } => self.render_form(id, form, error.as_deref(), p, cx),
        }
    }

    fn render_form(&self, id: &str, form: &Form, error: Option<&str>, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let row = |key: String, on: bool, multi: bool, label: String, handler: Box<dyn Fn(&mut Self, &mut Context<Self>)>, cx: &mut Context<Self>| {
            let glyph = match (multi, on) {
                (true, true) => "☑",
                (true, false) => "☐",
                (false, true) => "●",
                (false, false) => "○",
            };
            h_flex()
                .id(SharedString::from(key))
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(p.surface))
                .text_sm()
                .text_color(if on { p.text } else { p.muted })
                .child(div().w(px(16.)).text_color(if on { p.accent } else { p.muted }).child(glyph))
                .child(div().flex_1().child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    handler(this, cx);
                    cx.notify();
                }))
        };

        let mut body: Vec<AnyElement> = Vec::new();
        for (ni, node) in form.nodes.iter().enumerate() {
            let fid = id.to_owned();
            match node {
                FormNode::Heading(text) => body.push(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(text.clone()).into_any_element()),
                FormNode::Text(text) => body.push(div().text_sm().text_color(p.muted).child(text.clone()).into_any_element()),
                FormNode::Pre(text) => body.push(
                    div().max_h(px(160.)).overflow_hidden().px_2().py_1().rounded_md().bg(p.surface).font_family(cx.theme().mono_font_family.clone()).text_xs().text_color(p.muted).child(text.clone()).into_any_element(),
                ),
                FormNode::Field(field) => {
                    let el = match field {
                        FormField::Radio { choices, selected, other, .. } => v_flex()
                            .children(choices.iter().enumerate().map(|(ci, c)| {
                                let fid = fid.clone();
                                row(format!("f{ni}-{ci}"), *selected == Some(ci), false, c.label.clone(), Box::new(move |this, _| this.form_act(&fid, ni, ci)), cx)
                            }))
                            .child(div().px_2().py_1().child(Input::new(other).small()))
                            .into_any_element(),
                        FormField::Checks { choices, selected, other, lone, .. } => v_flex()
                            .children(choices.iter().enumerate().map(|(ci, c)| {
                                let fid = fid.clone();
                                row(format!("f{ni}-{ci}"), selected[ci], true, c.label.clone(), Box::new(move |this, _| this.form_act(&fid, ni, ci)), cx)
                            }))
                            .when(!*lone, |d| d.child(div().px_2().py_1().child(Input::new(other).small())))
                            .into_any_element(),
                        FormField::Select { choices, selected, .. } => v_flex()
                            .children(choices.iter().enumerate().map(|(ci, c)| {
                                let fid = fid.clone();
                                row(format!("f{ni}-{ci}"), *selected == Some(ci), false, c.label.clone(), Box::new(move |this, _| this.form_act(&fid, ni, ci)), cx)
                            }))
                            .into_any_element(),
                        FormField::Bool { text, value, .. } => v_flex()
                            .gap_1()
                            .child(div().text_sm().text_color(p.text).child(text.clone()))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child({
                                        let fid = fid.clone();
                                        let mut b = Button::new(SharedString::from(format!("f{ni}-yes"))).small().label("Yes");
                                        b = if *value == Some(true) { b.primary() } else { b.outline() };
                                        b.on_click(cx.listener(move |this, _, _, cx| {
                                            this.form_act(&fid, ni, 1);
                                            cx.notify();
                                        }))
                                    })
                                    .child({
                                        let fid = fid.clone();
                                        let mut b = Button::new(SharedString::from(format!("f{ni}-no"))).small().label("No");
                                        b = if *value == Some(false) { b.primary() } else { b.outline() };
                                        b.on_click(cx.listener(move |this, _, _, cx| {
                                            this.form_act(&fid, ni, 0);
                                            cx.notify();
                                        }))
                                    }),
                            )
                            .into_any_element(),
                        FormField::Text { label, entity, .. } => v_flex()
                            .gap_1()
                            .when(!label.is_empty(), |d| d.child(div().text_sm().text_color(p.muted).child(label.clone())))
                            .child(match entity {
                                TextEntity::Single(e) => Input::new(e).into_any_element(),
                                TextEntity::Multi(e) => Textarea::new(e).into_any_element(),
                            })
                            .into_any_element(),
                    };
                    body.push(el);
                }
            }
        }
        let (a, b) = (id.to_owned(), id.to_owned());
        v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(p.accent)
            .bg(p.surface_hi)
            .child(
                v_flex()
                    .id(SharedString::from(format!("form-{id}")))
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .gap_2()
                    .children(body),
            )
            .when_some(error.map(str::to_owned), |d, e| d.child(div().text_xs().text_color(p.danger).child(e)))
            .child(
                h_flex()
                    .gap_2()
                    .child(Button::new("form-submit").small().primary().label("Submit").on_click(cx.listener(move |this, _, _, cx| {
                        this.form_submit(&a, cx);
                        cx.notify();
                    })))
                    .child(Button::new("form-cancel").small().outline().label("Cancel").on_click(cx.listener(move |this, _, _, cx| {
                        this.answer_cancel(&b);
                        cx.notify();
                    }))),
            )
            .into_any_element()
    }

    fn model_chip(&self) -> String {
        let saved = self.saved.as_ref().and_then(|s| s.model.as_deref()).map(sessions::model_label);
        match self.state.as_ref().and_then(|s| s.model.as_ref()) {
            Some(model) => model.name.clone(),
            None => saved.unwrap_or_else(|| if self.starting { "starting…".into() } else { "model".into() }),
        }
    }

    fn suggestion_row(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.suggestions.is_empty() || self.streaming || !self.dialogs.is_empty() || !cx.global::<Config>().suggestions {
            return None;
        }
        if !self.input.read(cx).value().is_empty() {
            return None;
        }
        let chips = self.suggestions.iter().enumerate().map(|(i, text)| {
            let pick = text.clone();
            let chip = h_flex()
                .id(SharedString::from(format!("sug-{i}")))
                .max_w(px(420.))
                .gap_2()
                .px_3()
                .py_1()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .cursor_pointer()
                .text_sm()
                .text_color(p.muted)
                .hover(|s| s.text_color(p.text).border_color(p.accent))
                .when(i == 0, |d| d.child(div().text_xs().px_1().rounded_sm().bg(p.surface_hi).text_color(p.muted).child("Tab")))
                .child(div().min_w_0().truncate().child(text.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.use_suggestion(pick.clone(), window, cx)));
            anim::rise(chip, format!("sug-{i}-{}", text.len()), true, cx)
        });
        Some(h_flex().w_full().flex_wrap().gap_2().children(chips.collect::<Vec<_>>()).into_any_element())
    }

    fn completion_menu(&self, completion: &Completion, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let sel = self.menu_sel;
        let row = |i: usize| {
            h_flex()
                .id(SharedString::from(format!("comp-{i}")))
                .px_3()
                .py_1p5()
                .gap_3()
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .when(i == sel, |d| d.bg(p.surface))
                .hover(|s| s.bg(p.surface))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.menu_sel = i;
                    this.accept_completion(window, cx);
                }))
        };
        let (kind, rows): (&str, Vec<AnyElement>) = match completion {
            Completion::Slash(items) => (
                "slash",
                items
                    .iter()
                    .enumerate()
                    .map(|(i, (name, description))| {
                        row(i)
                            .child(div().text_color(if i == sel { p.accent } else { p.text }).child(format!("/{name}")))
                            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(p.muted).child(description.clone()))
                            .into_any_element()
                    })
                    .collect(),
            ),
            Completion::Mention { items, indexing, .. } => {
                let mut rows: Vec<AnyElement> = items
                    .iter()
                    .enumerate()
                    .map(|(i, path)| {
                        let (dir, name) = path.rsplit_once('/').map_or(("", path.as_str()), |(d, n)| (d, n));
                        row(i)
                            .child(div().text_color(if i == sel { p.accent } else { p.text }).child(name.to_owned()))
                            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(p.muted).child(dir.to_owned()))
                            .into_any_element()
                    })
                    .collect();
                if *indexing {
                    rows.push(div().px_3().py_1p5().text_xs().text_color(p.muted).child("Indexing project files…").into_any_element());
                }
                ("mention", rows)
            }
        };
        anim::fade(
            v_flex().w_full().p_1().rounded_xl().border_1().border_color(p.border).bg(p.surface_hi).children(rows),
            format!("menu-{kind}"),
            cx,
        )
    }

    fn model_menu_view(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.state.as_ref().and_then(|s| s.thinking_level).map(|l| format!("{l:?}").to_lowercase());
        let efforts: Vec<ConfiguredThinkingLevel> = self.state.as_ref().and_then(|s| s.thinking_levels.clone()).unwrap_or_default();
        anim::fade(
            v_flex()
                .id("model-menu")
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss_menus_on_press(cx)))
                .w_full()
                .p_1()
                .gap_1()
                .rounded_xl()
                .border_1()
                .border_color(p.border)
                .bg(p.surface_hi)
                .child(div().px_1().child(Input::new(&self.model_search).small()))
                .when(!efforts.is_empty(), |d| {
                    d.child(
                        h_flex()
                            .px_2()
                            .py_1()
                            .gap_1()
                            .items_center()
                            .child(div().text_xs().text_color(p.muted).mr_1().child("Effort"))
                            .children(efforts.into_iter().map(|level| {
                                let active = current.as_deref() == Some(level.as_str());
                                div()
                                    .id(SharedString::from(format!("effort-{}", level.as_str())))
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .border_1()
                                    .border_color(if active { p.accent } else { p.border })
                                    .text_color(if active { p.accent } else { p.text })
                                    .hover(|s| s.bg(p.surface))
                                    .child(level.as_str())
                                    .on_click(cx.listener(move |this, _, _, cx| this.set_effort(level, cx)))
                            })),
                    )
                })
                .child(
                    v_flex()
                        .id("model-list")
                        .max_h(px(230.))
                        .overflow_y_scroll()
                        .children(self.models.iter().enumerate().map(|(i, row)| {
                            let (provider, id) = (row.provider.clone(), row.id.clone());
                            let current = row.current == Some(true);
                            h_flex()
                                .id(SharedString::from(format!("model-{i}")))
                                .px_3()
                                .py_1p5()
                                .gap_2()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.surface))
                                .text_sm()
                                .text_color(if current { p.accent } else { p.text })
                                .child(div().flex_1().child(row.name.clone()))
                                .child(div().text_xs().text_color(p.muted).child(row.provider.clone()))
                                .on_click(cx.listener(move |this, _, _, cx| this.set_model(provider.clone(), id.clone(), cx)))
                        }))
                        .when(self.models.is_empty(), |d| d.child(div().px_3().py_2().text_sm().text_color(p.muted).child("No models match."))),
                ),
            "menu-model",
            cx,
        )
    }

    fn plus_menu_view(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let item = |id: &'static str, title: &'static str, hint: &'static str| {
            h_flex()
                .id(id)
                .px_3()
                .py_1p5()
                .gap_3()
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .text_color(p.text)
                .hover(|s| s.bg(p.surface))
                .child(div().child(title))
                .child(div().text_xs().text_color(p.muted).child(hint))
        };
        anim::fade(
            v_flex()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss_menus_on_press(cx)))
                .w(px(300.))
                .p_1()
                .rounded_xl()
                .border_1()
                .border_color(p.border)
                .bg(p.surface_hi)
                .child(item("plus-file", "Attach image or file", "or paste, or drop").on_click(cx.listener(|this, _, window, cx| this.attach_dialog(window, cx))))
                .child(item("plus-mention", "Mention a project file", "@").on_click(cx.listener(|this, _, window, cx| this.start_mention(window, cx)))),
            "menu-plus",
            cx,
        )
    }

    fn attachment_row(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .children(self.attachments.iter().enumerate().map(|(i, a)| {
                let chip = div()
                    .id(SharedString::from(format!("att-{i}")))
                    .relative()
                    .w(px(64.))
                    .h(px(64.))
                    .child(img(a.preview.clone()).size_full().rounded_lg().object_fit(ObjectFit::Cover))
                    .child(
                        div()
                            .id(SharedString::from(format!("att-x-{i}")))
                            .absolute()
                            .top(px(-4.))
                            .right(px(-4.))
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(p.surface_hi)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .text_color(p.muted)
                            .cursor_pointer()
                            .hover(|s| s.text_color(p.danger))
                            .child("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.attachments.remove(i);
                                cx.notify();
                            })),
                    );
                anim::rise(chip, format!("att-{i}-{}", a.bytes.len()), true, cx)
            }))
            .into_any_element()
    }

    /// The microphone: idle, waiting for omp, recording (red), or transcribing.
    fn mic_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = Button::new("mic").large().on_click(cx.listener(|this, _, window, cx| this.toggle_dictation(window, cx)));
        match self.voice_state() {
            voice::VoiceState::Idle => button.ghost().icon(Icon::new(IconName::Mic).size_6()),
            voice::VoiceState::Busy => button.ghost().icon(Icon::new(IconName::LoaderCircle).size_6()),
            voice::VoiceState::Recording => button.danger().icon(Icon::new(IconName::Mic).size_6()),
        }
        .into_any_element()
    }

    fn composer(&self, p: Palette, completion: Option<&Completion>, cx: &mut Context<Self>) -> AnyElement {
        let streaming = self.streaming;
        let thinking = match self.state.as_ref().and_then(|s| s.thinking_level) {
            Some(level) => format!("{level:?}"),
            None => self.saved.as_ref().and_then(|s| s.thinking.as_deref()).map(sessions::thinking_label).unwrap_or_else(|| "Thinking".into()),
        };
        let ctx = self.state.as_ref().and_then(|s| s.context_usage.as_ref()).map(|c| (c.percent as f32 / 100.0, format!("Context {:.0}% full ({} of {} tokens)", c.percent, c.tokens, c.context_window)));
        let queued = self.queue.0.len() + self.queue.1.len();
        v_flex()
            .w_full()
            .gap_2()
            .children(self.dialogs.iter().map(|d| anim::fade(div().w_full().child(self.render_dialog(d, p, cx)), format!("dialog-{}", d.id()), cx)))
            .when(self.exited, |d| {
                d.child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .items_center()
                        .rounded_xl()
                        .border_1()
                        .border_color(p.danger)
                        .bg(p.surface)
                        .child(div().flex_1().text_sm().text_color(p.text).child(if self.items.is_empty() { "omp stopped." } else { "omp stopped. Your chat is safe on disk." }))
                        .child(Button::new("restart-omp").small().primary().label("Restart").on_click(cx.listener(|this, _, _, cx| this.restart(cx)))),
                )
            })
            .children(self.suggestion_row(p, cx))
            .children(self.queue_strip(p, cx))
            .children(completion.map(|c| self.completion_menu(c, p, cx)))
            .when(self.plus_menu, |d| d.child(self.plus_menu_view(p, cx)))
            .when(self.model_menu, |d| d.child(self.model_menu_view(p, cx)))
            .child(
                v_flex()
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .min_h(px(60.))
                    .justify_center()
                    .gap_1()
                    .rounded_2xl()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .when(!self.attachments.is_empty(), |d| d.child(self.attachment_row(p, cx)))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(Button::new("plus").ghost().large().icon(Icon::new(IconName::Plus).size_6()).on_click(cx.listener(|this, _, window, cx| this.toggle_menu(false, window, cx))))
                            .child(div().flex_1().min_w_0().child(Textarea::new(&self.input).appearance(false)))
                            .child(self.mic_button(cx))
                            .child(if streaming {
                                Button::new("stop").danger().rounded(ButtonRounded::Size(px(18.))).icon(Icon::new(IconName::Square).size_4()).on_click(cx.listener(|this, _, _, cx| this.abort(cx))).into_any_element()
                            } else {
                                Button::new("send")
                                    .primary()
                                    .rounded(ButtonRounded::Size(px(18.)))
                                    .icon(Icon::new(IconName::ArrowUp).size_5())
                                    .on_click(cx.listener(|this, _, window, cx| this.submit(StreamingBehavior::Steer, window, cx)))
                                    .into_any_element()
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_2()
                    .gap_3()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .text_xs()
                            .text_color(p.muted)
                            .child(Icon::new(IconName::Folder).size_3p5())
                            .child(sessions::project_label(&self.cwd.to_string_lossy()))
                            .when_some(self.branch.clone(), |d, branch| d.child(div().ml_2().child(format!("⎇ {branch}")))),
                    )
                    .child(div().flex_1())
                    .when(queued > 0, |d| d.child(div().text_xs().text_color(p.muted).child(format!("{queued} queued"))))
                    .child(
                        Button::new("model-chip")
                            .ghost()
                            .xsmall()
                            .label(self.model_chip())
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_menu(true, window, cx))),
                    )
                    .child(Button::new("think-chip").ghost().xsmall().label(thinking).on_click(cx.listener(|this, _, _, cx| {
                        this.call_bg(CycleThinkingLevelCommand {}, cx, |this, _, cx| this.refresh_state(cx));
                    })))
                    .when_some(ctx, |d, (fraction, tip)| {
                        let color = if fraction > 0.85 { p.danger } else { p.accent };
                        d.child(
                            div()
                                .id("ctx-ring")
                                .px_1()
                                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                                .child(crate::ring::ring(fraction, color, p.border, px(16.))),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for ChatView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let content_width = cx.global::<Config>().content_width;
        let mono = cx.theme().mono_font_family.clone();
        let completion = self.completion(cx);
        if let Some(c) = &completion {
            let key = match c {
                Completion::Slash(items) => items.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(","),
                Completion::Mention { start, items, .. } => format!("{start}:{}", items.join(",")),
            };
            self.sync_menu_selection(key, c.len());
        }
        let first = self.items.len().saturating_sub(self.shown);
        let hidden = first;
        let rows: Vec<AnyElement> = self.items[first..]
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let ix = first + i;
                let el = self.render_item(ix, item, p, mono.clone(), cx);
                let actions = self.branch_actions(ix, item, cx);
                let current = self.current_match() == Some(ix);
                let row = div()
                    .id(SharedString::from(format!("row-{ix}")))
                    .w_full()
                    .group(format!("msg-{ix}"))
                    .when(current, |d| d.anchor_scroll(Some(self.search_anchor.clone())).border_l_2().border_color(p.accent).pl_2())
                    .child(el)
                    .children(actions);
                anim::rise(row, format!("item-{ix}"), ix >= self.fresh_from, cx)
            })
            .collect();
        let empty = self.items.is_empty();

        let panel = self.activity_open.then(|| self.activity_panel(p, cx));
        let main = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.add_paths(paths.paths().to_vec(), window, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.menu_move(-1, cx) {
                    cx.notify();
                    cx.stop_propagation();
                } else if this.edit_last_message(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.menu_move(1, cx) {
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, action: &Enter, window, cx| {
                if !action.shift && !action.secondary && this.accept_completion(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.accept_completion(window, cx) || this.take_first_suggestion(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::workspace::Dismiss, window, cx| {
                if !(this.close_menus(cx) || this.close_search(window, cx)) {
                    cx.propagate();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.close_menus(cx) || this.close_search(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.paste_attachment(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.header(p, cx))
            .children(self.search_bar(p, cx))
            .child(
                div()
                    .id("transcript")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(content_width))
                            .mx_auto()
                            .px_6()
                            .py_4()
                            .gap_5()
                            .when(hidden > 0 || self.history_truncated, |d| {
                                d.child(
                                    h_flex().w_full().justify_center().child(
                                        Button::new("earlier")
                                            .ghost()
                                            .xsmall()
                                            .label(if hidden > 0 { format!("Show {} earlier messages", hidden) } else { "Older history not loaded".into() })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.shown += PAGE;
                                                cx.notify();
                                            })),
                                    ),
                                )
                            })
                            .when(empty, |d| {
                                d.child(
                                    v_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .pt(px(80.))
                                        .font_family(mono.clone())
                                        .text_color(p.accent)
                                        .child(div().whitespace_nowrap().text_sm().child(WORDMARK.trim_matches('\n').to_string()))
                                        .child(div().text_sm().text_color(p.muted).child("What are we building?")),
                                )
                            })
                            .children(rows),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .child(v_flex().w_full().max_w(px(content_width)).mx_auto().px_6().pb_5().child(self.composer(p, completion.as_ref(), cx))),
            );
        h_flex().size_full().child(main).children(panel)
    }
}

/// Diff rows for an edit tool (its `details.diff`) or a file the `write` tool created. Empty otherwise.
fn tool_diff_rows(tool: &ToolBlock) -> Vec<diff::Row> {
    const MAX_ROWS: usize = 2000;
    if let Some(text) = &tool.diff {
        let mut rows = diff::parse(text);
        rows.truncate(MAX_ROWS);
        return rows;
    }
    if tool.name == "write" && !tool.is_error {
        if let Some(content) = tool.args.get("content").and_then(|c| c.as_str()) {
            return diff::from_new_file(content).into_iter().take(MAX_ROWS).collect();
        }
    }
    Vec::new()
}

/// File an edit or write call touched: `path`, or the `[path#tag]` header of a hashline edit.
fn tool_path(tool: &ToolBlock) -> Option<String> {
    if let Some(path) = tool.args.get("path").and_then(|p| p.as_str()) {
        return Some(path.to_owned());
    }
    let input = tool.args.get("input")?.as_str()?;
    let header = input.lines().find(|l| l.trim_start().starts_with('['))?;
    let inner = header.trim().trim_start_matches('[').split(']').next()?;
    Some(inner.split('#').next()?.to_owned())
}

fn render_diff(rows: &[diff::Row], file: Option<&str>, id: &str, p: Palette) -> AnyElement {
    let (adds, dels) = diff::stats(rows);
    v_flex()
        .w_full()
        .rounded_md()
        .border_1()
        .border_color(p.border)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .px_2()
                .py_1()
                .gap_2()
                .bg(p.surface_hi)
                .child(div().flex_1().min_w_0().truncate().text_color(p.text).child(file.unwrap_or("diff").to_owned()))
                .child(div().text_color(p.ok).child(format!("+{adds}")))
                .child(div().text_color(p.danger).child(format!("−{dels}"))),
        )
        .child(
            v_flex()
                .id(SharedString::from(format!("diff-{id}")))
                .max_h(px(380.))
                .overflow_y_scroll()
                .children(rows.iter().map(|row| {
                    let (marker, tint, color) = match row.kind {
                        diff::Kind::Add => ("+", Some(Hsla { a: 0.14, ..p.ok }), p.text),
                        diff::Kind::Del => ("−", Some(Hsla { a: 0.14, ..p.danger }), p.text),
                        diff::Kind::Ctx => (" ", None, p.muted),
                        diff::Kind::Gap => ("⋯", None, p.muted),
                    };
                    h_flex()
                        .w_full()
                        .when_some(tint, |d, t| d.bg(t))
                        .child(div().w(px(44.)).flex_shrink_0().pr_2().text_right().text_color(p.muted).child(row.num.clone()))
                        .child(div().w(px(14.)).flex_shrink_0().text_color(match row.kind {
                            diff::Kind::Add => p.ok,
                            diff::Kind::Del => p.danger,
                            _ => p.muted,
                        }).child(marker))
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_color(color).child(row.text.clone()))
                })),
        )
        .into_any_element()
}
