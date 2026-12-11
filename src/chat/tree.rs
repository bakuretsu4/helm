//! Rewind and fork from a message.
//!
//! * Rewind (`navigate_tree`): the conversation continues from just before a user message; that
//!   message's text returns to the composer for editing. Nothing is deleted: the old branch stays in
//!   the session file (omp's `/tree` shows it).
//! * Fork (`fork`): a new session holding the conversation up to and including the message.
//!
//! The transcript has no entry ids, so a clicked item is matched to its journal entry by counting
//! messages of the same kind from the end of the active branch.

use super::*;
use crate::sessions::BranchEntry;

/// What to do once the omp process of a resumed chat is up.
pub(super) enum TreeAction {
    Rewind { entry: BranchEntry, item: usize },
    Fork { entry: BranchEntry },
    /// Continue on another end of the conversation tree.
    Switch { leaf: String },
}

impl ChatView {
    /// The journal entry behind transcript item `ix`, or `None` when it is not saved yet.
    pub(super) fn entry_for_item(&self, ix: usize) -> Option<BranchEntry> {
        let path = self.session_path.as_ref()?;
        let user = match self.items.get(ix)? {
            VItem::User { pending: false, .. } => true,
            VItem::Assistant { .. } => false,
            _ => return None,
        };
        let same_kind = |item: &VItem| match item {
            VItem::User { pending: false, .. } => user,
            VItem::Assistant { .. } => !user,
            _ => false,
        };
        let from_end = self.items[ix + 1..].iter().filter(|i| same_kind(i)).count();
        let entries: Vec<BranchEntry> = sessions::branch_entries(path, self.leaf_override.as_deref()).into_iter().filter(|e| e.user == user).collect();
        entries.into_iter().rev().nth(from_end)
    }

    /// Whether rewind and fork are offered right now.
    pub(super) fn can_branch(&self) -> bool {
        !self.streaming && !self.starting && self.session_path.is_some() && self.prompts_in_flight == 0
    }

    /// Replaces the transcript with the branch that ends at `leaf`.
    fn reload_branch(&mut self, leaf: Option<&str>, cx: &mut Context<Self>) {
        let Some(path) = self.session_path.clone() else { return };
        let history = sessions::load_history_at(&path, leaf);
        self.history_truncated = history.truncated;
        self.items.clear();
        for item in history.items {
            let view = self.to_view(item, cx);
            self.items.push(view);
        }
        self.fresh_from = self.items.len();
        self.suggestions.clear();
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// The ends of this chat's conversation tree, for the branch picker.
    pub fn branches(&self) -> Vec<sessions::Branch> {
        match &self.session_path {
            Some(path) => sessions::branches(path, self.leaf_override.as_deref()),
            None => Vec::new(),
        }
    }

    pub fn switch_branch(&mut self, leaf: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_branch() {
            self.push_notice("Wait for the agent to finish before switching branches.".into(), false, cx);
            return;
        }
        self.run_tree_action(TreeAction::Switch { leaf }, window, cx);
    }

    /// Up in an empty composer brings the last message back for editing, like shell history.
    pub(super) fn edit_last_message(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let handle = self.input.read(cx).focus_handle(cx);
        if !handle.is_focused(window) || !self.input.read(cx).value().is_empty() || !self.attachments.is_empty() || !self.can_branch() {
            return false;
        }
        let Some(ix) = self.items.iter().rposition(|i| matches!(i, VItem::User { pending: false, .. })) else { return false };
        self.rewind_to(ix, window, cx);
        true
    }

    pub(super) fn rewind_to(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_for_item(ix) else {
            self.push_notice("That message is not saved yet.".into(), false, cx);
            return;
        };
        self.run_tree_action(TreeAction::Rewind { entry, item: ix }, window, cx);
    }

    pub(super) fn fork_from(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_for_item(ix) else {
            self.push_notice("That message is not saved yet.".into(), false, cx);
            return;
        };
        self.run_tree_action(TreeAction::Fork { entry }, window, cx);
    }

    /// Starts omp first when this is a resumed chat whose process has not been launched yet.
    pub(super) fn run_tree_action(&mut self, action: TreeAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            self.pending_tree = Some(action);
            self.start(cx);
            return;
        };
        match action {
            TreeAction::Rewind { entry, item } => {
                let command = NavigateTreeCommand { entry_id: entry.id.clone(), summarize: None, custom_instructions: None };
                cx.spawn_in(window, async move |this, cx| {
                    let result = cx.background_executor().spawn(async move { client.call(&command) }).await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(r) if !r.cancelled => {
                            let text = r.editor_text.or_else(|| match this.items.get(item) {
                                Some(VItem::User { text, .. }) => Some(text.clone()),
                                _ => None,
                            });
                            this.items.truncate(item);
                            this.suggestions.clear();
                            this.leaf_override = entry.parent.clone();
                            if let Some(text) = text {
                                let end = text.len();
                                this.input.update(cx, |input, cx| {
                                    input.set_value(text, window, cx);
                                    input.set_selections(vec![(end..end, false)], cx);
                                });
                            }
                            this.focus_input(window, cx);
                            this.refresh_state(cx);
                            cx.notify();
                        }
                        Ok(_) => {}
                        Err(error) => this.push_notice(format!("Could not rewind: {error}"), true, cx),
                    });
                })
                .detach();
            }
            TreeAction::Switch { leaf } => {
                let command = NavigateTreeCommand { entry_id: leaf.clone(), summarize: None, custom_instructions: None };
                cx.spawn_in(window, async move |this, cx| {
                    let result = cx.background_executor().spawn(async move { client.call(&command) }).await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(r) if !r.cancelled => {
                            this.leaf_override = Some(leaf.clone());
                            this.reload_branch(Some(&leaf), cx);
                            this.focus_input(window, cx);
                            this.refresh_state(cx);
                        }
                        Ok(_) => {}
                        Err(error) => this.push_notice(format!("Could not switch branch: {error}"), true, cx),
                    });
                })
                .detach();
            }
            TreeAction::Fork { entry } => {
                let command = ForkCommand { entry_id: Some(entry.id) };
                cx.spawn_in(window, async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let forked = client.call(&command)?;
                            let state = if forked.cancelled { None } else { Some(client.call(&GetStateCommand {})?) };
                            Ok::<_, Error>((forked, state))
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| match result {
                        Ok((_, Some(state))) => {
                            let Some(file) = state.session_file.clone() else { return };
                            this.session_path = Some(PathBuf::from(&file));
                            if let Some(name) = &state.session_name {
                                this.title = name.clone();
                            }
                            this.state = Some(state);
                            this.leaf_override = None;
                            let history = sessions::load_history(std::path::Path::new(&file));
                            this.history_truncated = history.truncated;
                            this.items.clear();
                            for item in history.items {
                                let view = this.to_view(item, cx);
                                this.items.push(view);
                            }
                            this.fresh_from = this.items.len();
                            this.suggestions.clear();
                            this.scroll.scroll_to_bottom();
                            cx.emit(ChatEvent::SessionChanged);
                            cx.notify();
                        }
                        Ok(_) => {}
                        Err(error) => this.push_notice(format!("Could not fork: {error}"), true, cx),
                    });
                })
                .detach();
            }
        }
    }
}
