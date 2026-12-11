//! Ctrl+F: find text in the transcript and jump between matches.

use super::*;

pub(super) struct Search {
    pub input: Entity<InputState>,
    /// Indexes into `items`, oldest first.
    pub matches: Vec<usize>,
    pub current: usize,
    _sub: Subscription,
}

/// Searchable plain text of one transcript item.
pub(super) fn item_text(item: &VItem) -> String {
    match item {
        VItem::User { text, .. } | VItem::Notice { text, .. } | VItem::Recap { text, .. } => text.clone(),
        VItem::Assistant { blocks } => blocks
            .iter()
            .filter_map(|b| match b {
                VBlock::Text { text, .. } => Some(text.clone()),
                VBlock::Tool(t) => Some(format!("{} {} {}", t.name, t.intent.as_deref().unwrap_or(""), t.result.as_deref().unwrap_or(""))),
                VBlock::Thinking(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        VItem::Side(card) => format!("{}\n{}", card.question, card.text),
    }
}

/// Indexes of the items containing `query`, ignoring case. An empty query matches nothing.
pub(super) fn find(items: &[VItem], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    items.iter().enumerate().filter(|(_, item)| item_text(item).to_lowercase().contains(&query)).map(|(ix, _)| ix).collect()
}

impl ChatView {
    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            let handle = search.input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in this chat"));
        let _sub = cx.subscribe_in(&input, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.search_changed(window, cx),
            InputEvent::PressEnter { .. } => this.step_search(1, window, cx),
            _ => {}
        });
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.search = Some(Search { input, matches: Vec::new(), current: 0, _sub });
        cx.notify();
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.search.take().is_none() {
            return false;
        }
        self.focus_input(window, cx);
        cx.notify();
        true
    }

    fn search_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &self.search else { return };
        let query = search.input.read(cx).value().to_string();
        let matches = find(&self.items, &query);
        if let Some(search) = &mut self.search {
            search.current = matches.len().saturating_sub(1);
            search.matches = matches;
        }
        self.jump_to_match(window, cx);
    }

    pub(super) fn step_search(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else { return };
        let n = search.matches.len() as isize;
        if n == 0 {
            return;
        }
        search.current = (search.current as isize + delta).rem_euclid(n) as usize;
        self.jump_to_match(window, cx);
    }

    /// Reveals the current match: the transcript only renders the newest `shown` items, and the
    /// row has to be laid out before it can be scrolled to.
    fn jump_to_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.search.as_ref().and_then(|s| s.matches.get(s.current).copied()) else {
            cx.notify();
            return;
        };
        self.shown = self.shown.max(self.items.len() - ix);
        cx.notify();
        let anchor = self.search_anchor.clone();
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(80)).await;
            let _ = cx.update(|window, cx| anchor.scroll_to(window, cx));
        })
        .detach();
    }

    pub(super) fn current_match(&self) -> Option<usize> {
        self.search.as_ref().and_then(|s| s.matches.get(s.current).copied())
    }

    pub(super) fn search_bar(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let search = self.search.as_ref()?;
        let empty = search.input.read(cx).value().trim().is_empty();
        let status = if empty {
            String::new()
        } else if search.matches.is_empty() {
            "No matches".to_owned()
        } else {
            format!("{} of {}", search.current + 1, search.matches.len())
        };
        Some(
            h_flex()
                .w_full()
                .px_5()
                .py_2()
                .gap_2()
                .items_center()
                .flex_shrink_0()
                .border_b_1()
                .border_color(p.border)
                .child(div().w(px(280.)).child(Input::new(&search.input).small()))
                .child(div().w(px(80.)).text_xs().text_color(p.muted).child(status))
                .child(Button::new("find-prev").ghost().xsmall().label("Prev").on_click(cx.listener(|this, _, window, cx| this.step_search(-1, window, cx))))
                .child(Button::new("find-next").ghost().xsmall().label("Next").on_click(cx.listener(|this, _, window, cx| this.step_search(1, window, cx))))
                .child(div().flex_1())
                .child(Button::new("find-close").ghost().xsmall().label("Close").on_click(cx.listener(|this, _, window, cx| {
                    this.close_search(window, cx);
                })))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{find, item_text};
    use crate::chat::{VBlock, VItem};

    fn user(text: &str) -> VItem {
        VItem::User { text: text.into(), images: 0, thumbs: Vec::new(), pending: false }
    }

    #[test]
    fn find_ignores_case_and_returns_item_indexes() {
        let items = vec![user("Deploy the Service"), VItem::Notice { text: "unrelated".into(), error: false }, user("service is up")];
        assert_eq!(find(&items, "SERVICE"), [0, 2]);
        assert_eq!(find(&items, "  "), Vec::<usize>::new());
        assert_eq!(find(&items, "missing"), Vec::<usize>::new());
        assert_eq!(item_text(&VItem::Assistant { blocks: vec![VBlock::Thinking("secret".into())] }), "");
    }
}
