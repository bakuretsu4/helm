//! `/btw`: a question answered by omp on the side, without entering the conversation.

use super::*;
use gpui_kit::prelude::FluentBuilder as _;

pub(super) enum SideStatus {
    Running,
    Done,
    Cancelled,
    Failed(String),
}

pub(super) struct SideCard {
    pub id: Option<String>,
    pub question: String,
    pub text: String,
    pub state: Entity<TextViewState>,
    pub status: SideStatus,
}

/// The question in a `/btw <question>` message.
pub(super) fn question(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("/btw")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim()).filter(|q| !q.is_empty())
}

impl ChatView {
    pub(super) fn ask_side(&mut self, question: String, cx: &mut Context<Self>) {
        if self.client.is_none() {
            self.pending_side = Some(question);
            self.start(cx);
            return;
        }
        let state = cx.new(|cx| TextViewState::markdown("", cx));
        self.items.push(VItem::Side(SideCard { id: None, question: question.clone(), text: String::new(), state, status: SideStatus::Running }));
        self.scroll.scroll_to_bottom();
        self.call_bg(BtwCommand { question, record_id: None, inject: None }, cx, |this, result, cx| {
            if let Err(error) = result {
                this.fail_side(None, error.to_string(), cx);
            }
        });
        cx.notify();
    }

    pub(super) fn cancel_side(&mut self, cx: &mut Context<Self>) {
        self.call_bg(BtwCancelCommand { record_id: None }, cx, |_, _, _| {});
    }

    pub(super) fn dismiss_side(&mut self, ix: usize, cx: &mut Context<Self>) {
        if matches!(self.items.get(ix), Some(VItem::Side(_))) {
            self.items.remove(ix);
            cx.notify();
        }
    }

    fn side_card(&mut self, id: &str, question: &str) -> Option<&mut SideCard> {
        let by_id = self.items.iter().position(|i| matches!(i, VItem::Side(c) if c.id.as_deref() == Some(id)));
        let ix = by_id.or_else(|| self.items.iter().rposition(|i| matches!(i, VItem::Side(c) if c.id.is_none() && c.question == question)))?;
        match &mut self.items[ix] {
            VItem::Side(card) => Some(card),
            _ => None,
        }
    }

    fn fail_side(&mut self, id: Option<&str>, message: String, cx: &mut Context<Self>) {
        let card = self.items.iter_mut().rev().find_map(|i| match i {
            VItem::Side(c) if id.map_or(matches!(c.status, SideStatus::Running), |id| c.id.as_deref() == Some(id)) => Some(c),
            _ => None,
        });
        if let Some(card) = card {
            card.status = SideStatus::Failed(message);
            cx.notify();
        }
    }

    pub(super) fn on_btw_record(&mut self, record: BtwHistoryRecord, cx: &mut Context<Self>) {
        let Some(card) = self.side_card(&record.id, record.question.trim()) else { return };
        card.id = Some(record.id.clone());
        card.status = match record.status {
            BtwStatus::Running => SideStatus::Running,
            BtwStatus::Complete => SideStatus::Done,
            BtwStatus::Cancelled | BtwStatus::Interrupted => SideStatus::Cancelled,
            BtwStatus::Error => SideStatus::Failed(record.error.clone().unwrap_or_else(|| "The question failed.".into())),
        };
        if record.status != BtwStatus::Running && card.text != record.answer {
            card.text = record.answer.clone();
            card.state.update(cx, |s, cx| s.set_text(&record.answer, cx));
        }
        cx.notify();
    }

    pub(super) fn on_btw_delta(&mut self, id: &str, delta: &str, cx: &mut Context<Self>) {
        let card = self.items.iter_mut().find_map(|i| match i {
            VItem::Side(c) if c.id.as_deref() == Some(id) => Some(c),
            _ => None,
        });
        if let Some(card) = card {
            card.text.push_str(delta);
            card.state.update(cx, |s, cx| s.push_str(delta, cx));
            cx.notify();
        }
    }

    pub(super) fn render_side(&self, ix: usize, card: &SideCard, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let running = matches!(card.status, SideStatus::Running);
        let status = match &card.status {
            SideStatus::Running => None,
            SideStatus::Done => None,
            SideStatus::Cancelled => Some(("Cancelled".to_owned(), p.muted)),
            SideStatus::Failed(e) => Some((e.clone(), p.danger)),
        };
        v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .child(
                h_flex()
                    .justify_between()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.accent).child("SIDE QUESTION"))
                    .child(if running {
                        Button::new("side-cancel").ghost().xsmall().label("Cancel").on_click(cx.listener(|this, _, _, cx| this.cancel_side(cx)))
                    } else {
                        Button::new(SharedString::from(format!("side-x-{ix}"))).ghost().xsmall().label("Dismiss").on_click(cx.listener(move |this, _, _, cx| this.dismiss_side(ix, cx)))
                    }),
            )
            .child(div().text_sm().text_color(p.muted).child(card.question.clone()))
            .when(!card.text.is_empty(), |d| d.child(div().w_full().text_sm().child(TextView::new(&card.state).selectable(true))))
            .when(running && card.text.is_empty(), |d| d.child(div().text_xs().text_color(p.muted).child("Thinking…")))
            .when_some(status, |d, (text, color)| d.child(div().text_xs().text_color(color).child(text)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::question;

    #[test]
    fn only_a_btw_with_a_question_is_a_side_question() {
        assert_eq!(question("/btw why is the sky blue?"), Some("why is the sky blue?"));
        assert_eq!(question("/btw\n  two lines"), Some("two lines"));
        assert_eq!(question("/btw"), None);
        assert_eq!(question("/btw   "), None);
        assert_eq!(question("/btwx hello"), None);
        assert_eq!(question("tell me /btw something"), None);
    }
}
