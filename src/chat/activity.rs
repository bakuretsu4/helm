//! Activity panel (todos and subagents) and the queued-message strip.

use super::*;
use crate::{
    anim, attach,
    subagents::{self, Status, Subagent},
};
use gpui_kit::prelude::FluentBuilder as _;

impl ChatView {
    // ---- state --------------------------------------------------------------------------

    /// Ask omp for subagent progress frames and fetch what already exists. Runs once the process is up.
    pub(super) fn init_subagents(&mut self, cx: &mut Context<Self>) {
        self.call_bg(SetSubagentSubscriptionCommand { level: SubagentSubscriptionLevel::Progress }, cx, |_, _, _| {});
        self.call_bg(GetSubagentsCommand {}, cx, |this, result, cx| {
            if let Ok(snapshots) = result {
                for snap in &snapshots {
                    let incoming = Subagent::from_snapshot(snap);
                    let entry = subagents::entry(&mut this.subagents, &incoming.id, &incoming.agent, incoming.index);
                    *entry = incoming;
                }
                this.maybe_open_activity();
                cx.notify();
            }
        });
    }

    pub(super) fn on_subagent_lifecycle(&mut self, p: &SubagentLifecyclePayload, cx: &mut Context<Self>) {
        let entry = subagents::entry(&mut self.subagents, &p.id, &p.agent, p.index);
        entry.apply_lifecycle(p.status, p.description.as_deref());
        self.maybe_open_activity();
        cx.notify();
    }

    pub(super) fn on_subagent_progress(&mut self, p: &SubagentProgressPayload, cx: &mut Context<Self>) {
        let id = p.progress.get("id").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| format!("{}-{}", p.agent, p.index));
        let entry = subagents::entry(&mut self.subagents, &id, &p.agent, p.index);
        entry.apply_progress(&p.progress);
        self.maybe_open_activity();
        cx.notify();
    }

    /// The panel opens by itself the first time there is something to show, unless the user already toggled it.
    pub(super) fn maybe_open_activity(&mut self) {
        let has_todos = self.state.as_ref().is_some_and(|s| s.todo_phases.iter().any(|p| !p.tasks.is_empty()));
        if !self.activity_touched && (!self.subagents.is_empty() || has_todos || self.goal_active()) {
            self.activity_open = true;
        }
    }

    pub(super) fn activity_count(&self) -> usize {
        let running = self.subagents.iter().filter(|a| !a.status.finished()).count();
        let open_todos = self
            .state
            .as_ref()
            .map(|s| s.todo_phases.iter().flat_map(|p| &p.tasks).filter(|t| matches!(t.status, TodoStatus::Pending | TodoStatus::InProgress)).count())
            .unwrap_or(0);
        running + open_todos + usize::from(self.goal_active())
    }

    pub(super) fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        self.call_bg(GetSessionStatsCommand {}, cx, |this, result, cx| {
            if let Ok(stats) = result {
                this.stats = Some(stats);
                cx.notify();
            }
        });
    }

    fn usage_section(&self, p: Palette) -> Option<AnyElement> {
        let stats = self.stats.as_ref().filter(|s| s.total_messages > 0)?;
        let line = |label: &str, value: String| {
            h_flex().justify_between().gap_2().child(div().text_sm().text_color(p.muted).child(label.to_owned())).child(div().text_sm().text_color(p.text).child(value))
        };
        let t = &stats.tokens;
        Some(
            v_flex()
                .gap_1()
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child("USAGE"))
                .child(line("Cost", format!("${:.4}", stats.cost)))
                .child(line("Messages", format!("{} sent · {} replies", stats.user_messages, stats.assistant_messages)))
                .child(line("Tool calls", stats.tool_calls.to_string()))
                .child(line("Tokens", format!("{} in · {} out", goal::tokens(t.input), goal::tokens(t.output))))
                .child(line("Cache", format!("{} read · {} written", goal::tokens(t.cache_read), goal::tokens(t.cache_write))))
                .when_some(stats.context_usage.as_ref(), |d, c| d.child(line("Context", format!("{} of {} ({:.0}%)", goal::tokens(c.tokens), goal::tokens(c.context_window), c.percent))))
                .into_any_element(),
        )
    }

    pub(super) fn cancel_subagent(&mut self, id: String, cx: &mut Context<Self>) {
        self.call_bg(CancelSubagentCommand { subagent_id: id }, cx, |_, _, _| {});
    }

    pub(super) fn send_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.steer_target.clone() else { return };
        let text = self.steer_input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.steer_input.update(cx, |input, cx| input.set_value("", window, cx));
        self.call_bg(SteerSubagentCommand { subagent_id: target, message: text }, cx, |this, result, cx| {
            if let Err(error) = result {
                this.push_notice(format!("Could not steer the subagent: {error}"), true, cx);
            }
        });
    }

    // ---- queue ----------------------------------------------------------------------------

    /// Take a queued message back. With `restore` its text (and pictures) return to the composer for editing.
    fn unqueue(&mut self, which: QueuedMessageQueue, text: String, restore: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let command = RemoveQueuedMessageCommand { message: text.clone(), queue: which };
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_executor().spawn(async move { client.call(&command) }).await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(removed) if removed.removed => {
                    if let Some(at) = this.items.iter().rposition(|i| matches!(i, VItem::User { pending: true, text: t, .. } if *t == text)) {
                        this.items.remove(at);
                    }
                    if restore {
                        let current = this.input.read(cx).value().to_string();
                        let joined = if current.is_empty() { text.clone() } else { format!("{current}\n{text}") };
                        let end = joined.len();
                        this.input.update(cx, |input, cx| {
                            input.set_value(joined, window, cx);
                            input.set_selections(vec![(end..end, false)], cx);
                        });
                        for image in removed.images.iter().flatten() {
                            match attach::from_content(image) {
                                Ok(a) => this.attachments.push(a),
                                Err(e) => this.push_notice(e, true, cx),
                            }
                        }
                        this.focus_input(window, cx);
                    }
                    cx.notify();
                }
                Ok(_) => this.push_notice("That message was already delivered.".into(), false, cx),
                Err(error) => this.push_notice(format!("Could not remove the queued message: {error}"), true, cx),
            });
        })
        .detach();
    }

    fn promote_queued(&mut self, text: String, cx: &mut Context<Self>) {
        self.call_bg(PromoteQueuedMessageCommand { message: text }, cx, |_, _, _| {});
    }

    // ---- views -----------------------------------------------------------------------------

    pub(super) fn queue_strip(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (steering, follow_up) = &self.queue;
        if steering.is_empty() && follow_up.is_empty() {
            return None;
        }
        let live = self.queue_live;
        let row = |which: QueuedMessageQueue, i: usize, text: &String, locked: bool| {
            let is_follow = matches!(which, QueuedMessageQueue::FollowUp);
            let (t_edit, t_drop, t_now) = (text.clone(), text.clone(), text.clone());
            h_flex()
                .id(SharedString::from(format!("queued-{}-{i}", if is_follow { "f" } else { "s" })))
                .w_full()
                .gap_2()
                .px_2()
                .py_1()
                .items_center()
                .child(div().w(px(52.)).flex_shrink_0().text_xs().text_color(p.accent).child(if is_follow { "next" } else if locked { "sent" } else { "steer" }))
                .child(div().flex_1().min_w_0().truncate().text_sm().text_color(p.muted).child(text.clone()))
                .when(!locked, |d| {
                    d.child(Button::new(SharedString::from(format!("q-edit-{is_follow}-{i}"))).ghost().xsmall().label("Edit").on_click(
                        cx.listener(move |this, _, window, cx| this.unqueue(which, t_edit.clone(), true, window, cx)),
                    ))
                    .when(is_follow, |d| {
                        d.child(Button::new(SharedString::from(format!("q-now-{i}"))).ghost().xsmall().label("Send now").on_click(
                            cx.listener(move |this, _, _, cx| this.promote_queued(t_now.clone(), cx)),
                        ))
                    })
                    .child(Button::new(SharedString::from(format!("q-drop-{is_follow}-{i}"))).ghost().xsmall().label("×").on_click(
                        cx.listener(move |this, _, window, cx| this.unqueue(which, t_drop.clone(), false, window, cx)),
                    ))
                })
        };
        let rows: Vec<AnyElement> = steering
            .iter()
            .enumerate()
            .map(|(i, t)| row(QueuedMessageQueue::Steering, i, t, i < live).into_any_element())
            .chain(follow_up.iter().enumerate().map(|(i, t)| row(QueuedMessageQueue::FollowUp, i, t, false).into_any_element()))
            .collect();
        Some(anim::fade(
            v_flex().w_full().py_1().rounded_xl().border_1().border_color(p.border).bg(p.surface).children(rows),
            "queue-strip",
            cx,
        ))
    }

    pub(super) fn activity_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let phases: Vec<&TodoPhase> = self.state.as_ref().map(|s| s.todo_phases.iter().filter(|ph| !ph.tasks.is_empty()).collect()).unwrap_or_default();
        let section = |title: &str| div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(title.to_uppercase());
        let todos = v_flex().gap_2().child(section("Todos")).children(phases.iter().map(|phase| {
            v_flex()
                .gap_1()
                .child(div().text_sm().text_color(p.text).font_weight(FontWeight::MEDIUM).child(phase.name.clone()))
                .children(phase.tasks.iter().map(|task| {
                    let (glyph, color, text_color) = match task.status {
                        TodoStatus::Pending => ("○", p.muted, p.text),
                        TodoStatus::InProgress => ("◐", p.accent, p.text),
                        TodoStatus::Completed => ("●", p.ok, p.muted),
                        TodoStatus::Abandoned => ("⊘", p.muted, p.muted),
                    };
                    h_flex()
                        .gap_2()
                        .items_start()
                        .child(div().w(px(14.)).flex_shrink_0().text_sm().text_color(color).child(glyph))
                        .child(div().flex_1().min_w_0().text_sm().text_color(text_color).child(task.content.clone()))
                }))
        }));
        let agents = v_flex().gap_2().child(section("Subagents")).children(self.subagents.iter().map(|a| self.subagent_card(a, p, cx)));
        let steering = self.steer_target.as_ref().and_then(|id| self.subagents.iter().find(|a| &a.id == id));
        v_flex()
            .id("activity-panel")
            .relative()
            .w(px(cx.global::<Config>().activity_width))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(p.border)
            .bg(Hsla { a: 0.72, ..p.bg })
            .child(crate::workspace::resize_handle("activity-resize", crate::workspace::ActivityDrag, false, p.accent))
            .child(
                v_flex()
                    .id("activity-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .py_4()
                    .gap_5()
                    .child(self.goal_section(p, cx))
                    .when(phases.is_empty() && self.subagents.is_empty(), |d| {
                        d.child(div().text_sm().text_color(p.muted).child("Todo lists and subagents appear here while the agent works."))
                    })
                    .when(!phases.is_empty(), |d| d.child(todos))
                    .when(!self.subagents.is_empty(), |d| d.child(agents))
                    .children(self.usage_section(p)),
            )
            .when_some(steering, |d, a| {
                d.child(
                    v_flex()
                        .gap_2()
                        .p_3()
                        .border_t_1()
                        .border_color(p.border)
                        .child(div().text_xs().text_color(p.muted).child(format!("Steer {}", a.agent)))
                        .child(Input::new(&self.steer_input).small())
                        .child(
                            h_flex()
                                .gap_2()
                                .child(Button::new("steer-send").small().primary().label("Send").on_click(cx.listener(|this, _, window, cx| this.send_steer(window, cx))))
                                .child(Button::new("steer-close").small().outline().label("Close").on_click(cx.listener(|this, _, _, cx| {
                                    this.steer_target = None;
                                    cx.notify();
                                }))),
                        ),
                )
            })
            .into_any_element()
    }

    fn subagent_card(&self, a: &Subagent, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let (dot, label) = match a.status {
            Status::Pending => (p.muted, "pending"),
            Status::Running => (p.accent, "running"),
            Status::Completed => (p.ok, "done"),
            Status::Failed => (p.danger, "failed"),
            Status::Aborted => (p.muted, "cancelled"),
        };
        let (cancel_id, steer_id) = (a.id.clone(), a.id.clone());
        let stats = {
            let mut parts = Vec::new();
            if a.tools > 0 {
                parts.push(if a.tools == 1 { "1 tool".to_owned() } else { format!("{} tools", a.tools) });
            }
            if a.tokens > 0 {
                parts.push(if a.tokens >= 1000 { format!("{:.1}k tok", a.tokens as f64 / 1000.0) } else { format!("{} tok", a.tokens) });
            }
            if let Some(pc) = a.percent {
                parts.push(format!("{pc}%"));
            }
            parts.join(" · ")
        };
        let bullet = div().text_xs().text_color(dot).child("●");
        v_flex()
            .id(SharedString::from(format!("agent-{}", a.id)))
            .w_full()
            .gap_1()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(if a.status == Status::Running { anim::pulse(bullet, format!("agent-dot-{}", a.id), cx) } else { bullet.into_any_element() })
                    .child(div().flex_1().min_w_0().truncate().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child(a.agent.clone()))
                    .child(div().text_xs().text_color(dot).child(label)),
            )
            .when(!a.description.is_empty(), |d| d.child(div().text_xs().text_color(p.muted).child(a.description.clone())))
            .when(!a.activity.is_empty(), |d| {
                d.child(div().text_xs().text_color(p.text).font_family(cx.theme().mono_font_family.clone()).truncate().child(a.activity.clone()))
            })
            .children(a.recent.iter().rev().take(if a.status.finished() { 0 } else { 3 }).map(|line| {
                div().text_xs().text_color(p.muted).font_family(cx.theme().mono_font_family.clone()).truncate().child(line.clone())
            }))
            .when(!stats.is_empty(), |d| d.child(div().text_xs().text_color(p.muted).child(stats)))
            .when(!a.status.finished(), |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .pt_1()
                        .child(Button::new(SharedString::from(format!("steer-{}", a.id))).ghost().xsmall().label("Steer").on_click(cx.listener(move |this, _, _, cx| {
                            this.steer_target = Some(steer_id.clone());
                            cx.notify();
                        })))
                        .child(Button::new(SharedString::from(format!("cancel-{}", a.id))).ghost().xsmall().label("Cancel").on_click(cx.listener(move |this, _, _, cx| {
                            this.cancel_subagent(cancel_id.clone(), cx);
                        }))),
                )
            })
            .into_any_element()
    }
}
