//! Goal mode: one objective omp keeps working on across turns, shown at the top of the Activity panel.

use super::*;
use gpui_kit::prelude::FluentBuilder as _;

fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s}s"),
        (0, m) => format!("{m}m {:02}s", s % 60),
        (h, m) => format!("{h}h {m:02}m"),
    }
}

pub(super) fn tokens(n: i64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.1}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

/// One line of progress: tokens (with the budget, if any) and elapsed time.
pub(super) fn goal_stats(goal: &Goal) -> String {
    let used = match goal.token_budget {
        Some(budget) => format!("{} of {} tokens", tokens(goal.tokens_used), tokens(budget)),
        None => format!("{} tokens", tokens(goal.tokens_used)),
    };
    format!("{used} · {}", duration(goal.time_used_seconds))
}

impl ChatView {
    pub(super) fn goal_active(&self) -> bool {
        self.state.as_ref().and_then(|s| s.goal.as_ref()).is_some_and(|g| matches!(g.goal.status, GoalStatus::Active | GoalStatus::Paused | GoalStatus::BudgetLimited))
    }

    pub(super) fn goal_op(&mut self, op: GoalOp, objective: Option<String>, cx: &mut Context<Self>) {
        self.call_bg(GoalCommand { op, objective, token_budget: None }, cx, |this, result, cx| match result {
            Ok(_) => this.refresh_state(cx),
            Err(error) => this.push_notice(format!("Goal: {error}"), true, cx),
        });
    }

    pub(super) fn start_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let objective = self.goal_input.read(cx).value().trim().to_owned();
        if objective.is_empty() {
            return;
        }
        self.goal_input.update(cx, |input, cx| input.set_value("", window, cx));
        if self.client.is_some() {
            self.goal_op(GoalOp::Create, Some(objective), cx);
        } else {
            self.pending_goal = Some(objective);
            self.start(cx);
        }
    }

    pub(super) fn goal_section(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let goal = self.state.as_ref().and_then(|s| s.goal.as_ref()).map(|g| &g.goal);
        let title = div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child("GOAL");
        let new_goal = v_flex()
            .gap_2()
            .child(Input::new(&self.goal_input).small())
            .child(Button::new("goal-start").small().outline().label("Start goal").on_click(cx.listener(|this, _, window, cx| this.start_goal(window, cx))));
        let Some(goal) = goal else {
            return v_flex().gap_2().child(title).child(new_goal).into_any_element();
        };
        let (label, color) = match goal.status {
            GoalStatus::Active => ("active", p.accent),
            GoalStatus::Paused => ("paused", p.muted),
            GoalStatus::BudgetLimited => ("budget reached", p.danger),
            GoalStatus::Complete => ("complete", p.ok),
            GoalStatus::Dropped => ("dropped", p.muted),
        };
        let live = matches!(goal.status, GoalStatus::Active | GoalStatus::Paused | GoalStatus::BudgetLimited);
        let button = |id: &'static str, text: &'static str, op: GoalOp, cx: &mut Context<Self>| {
            Button::new(id).small().outline().label(text).on_click(cx.listener(move |this, _, _, cx| this.goal_op(op, None, cx)))
        };
        v_flex()
            .gap_2()
            .child(title)
            .child(
                v_flex()
                    .gap_1()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(p.border)
                    .child(h_flex().justify_between().child(div().text_xs().text_color(color).child(label)).child(div().text_xs().text_color(p.muted).child(goal_stats(goal))))
                    .child(div().text_sm().text_color(p.text).child(goal.objective.clone()))
                    .when(live, |d| {
                        d.child(
                            h_flex()
                                .gap_2()
                                .mt_1()
                                .when(goal.status == GoalStatus::Active, |d| d.child(button("goal-pause", "Pause", GoalOp::Pause, cx)))
                                .when(goal.status != GoalStatus::Active, |d| d.child(button("goal-resume", "Resume", GoalOp::Resume, cx)))
                                .child(button("goal-drop", "Drop", GoalOp::Drop, cx)),
                        )
                    }),
            )
            .when(!live, |d| d.child(new_goal))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{duration, tokens};

    #[test]
    fn durations_and_token_counts_read_short() {
        assert_eq!(duration(7.4), "7s");
        assert_eq!(duration(245.0), "4m 05s");
        assert_eq!(duration(3.0 * 3600.0 + 125.0), "3h 02m");
        assert_eq!(tokens(950), "950");
        assert_eq!(tokens(12_340), "12.3k");
        assert_eq!(tokens(2_500_000), "2.5M");
    }
}
