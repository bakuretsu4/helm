//! Composer behaviour: `/` and `@` completion, attachments, pasted/dropped files, suggestions and recaps.

use std::time::Duration;

use super::*;
use crate::{attach, files};

/// What the completion menu is currently offering, derived from the draft and cursor.
pub(super) enum Completion {
    Slash(Vec<(String, String)>),
    Mention { start: usize, items: Vec<String>, indexing: bool },
}

impl Completion {
    pub(super) fn len(&self) -> usize {
        match self {
            Completion::Slash(items) => items.len(),
            Completion::Mention { items, .. } => items.len(),
        }
    }
}

impl ChatView {
    /// Scripted-run hook (`OMP_UI_DRAFT`, `OMP_UI_ATTACH`): fill the composer as if the user had typed.
    pub fn preload(&mut self, draft: Option<String>, attach: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(which) = std::env::var_os("OMP_UI_EXPAND") {
            // `1` expands every tool card; anything else is a comma-separated list of tool names.
            let which = which.to_string_lossy().into_owned();
            for item in &self.items {
                if let VItem::Assistant { blocks } = item {
                    for block in blocks {
                        if let VBlock::Tool(tool) = block {
                            if which == "1" || which.split(',').any(|n| n == tool.name) {
                                self.expanded.insert(format!("tool-{}", tool.id));
                            }
                        }
                    }
                }
            }
        }
        if let Some(path) = attach {
            self.add_paths(vec![path], window, cx);
        }
        if let Some(text) = draft {
            let end = text.len();
            self.input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.set_selections(vec![(end..end, false)], cx);
            });
            self.on_draft_changed(cx);
        }
    }

    pub(super) fn draft(&self, cx: &App) -> (String, usize) {
        let input = self.input.read(cx);
        (input.value().to_string(), input.cursor())
    }

    pub(super) fn completion(&self, cx: &App) -> Option<Completion> {
        if !cx.global::<Config>().autocomplete {
            return None;
        }
        let (text, cursor) = self.draft(cx);
        if self.menu_dismissed.as_deref() == Some(text.as_str()) {
            return None;
        }
        if let Some(query) = files::slash_at(&text, cursor) {
            let query = query.to_lowercase();
            let items: Vec<(String, String)> = self
                .commands
                .iter()
                .filter(|c| c.name.trim_start_matches('/').to_lowercase().starts_with(&query))
                .take(8)
                .map(|c| (c.name.trim_start_matches('/').to_owned(), c.description.clone().unwrap_or_default()))
                .collect();
            return (!items.is_empty()).then_some(Completion::Slash(items));
        }
        let (start, query) = files::mention_at(&text, cursor)?;
        match &self.files {
            None => Some(Completion::Mention { start, items: Vec::new(), indexing: true }),
            Some(list) => {
                let items: Vec<String> = files::search(list, query, 8).into_iter().map(str::to_owned).collect();
                (!items.is_empty()).then_some(Completion::Mention { start, items, indexing: false })
            }
        }
    }

    /// Keeps the highlighted row valid for the current query; call once per render.
    pub(super) fn sync_menu_selection(&mut self, key: String, len: usize) {
        if self.menu_key != key {
            self.menu_key = key;
            self.menu_sel = 0;
        }
        self.menu_sel = self.menu_sel.min(len.saturating_sub(1));
    }

    pub(super) fn on_draft_changed(&mut self, cx: &mut Context<Self>) {
        self.activity += 1;
        self.recap_task = None;
        self.plus_menu = false;
        let (text, _) = self.draft(cx);
        if text.contains('@') && cx.global::<Config>().autocomplete {
            self.load_files(cx);
        }
        // A resumed chat has no omp yet, so it knows no commands; typing a slash starts it (once, so a failing
        // start is not retried on every key).
        if text == "/" && self.commands.is_empty() {
            self.ensure_started(cx);
        }
        cx.notify();
    }

    pub(super) fn start_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plus_menu = false;
        self.input.update(cx, |input, cx| input.insert("@", window, cx));
        self.load_files(cx);
        self.focus_input(window, cx);
        cx.notify();
    }

    fn load_files(&mut self, cx: &mut Context<Self>) {
        if self.files.is_some() || self.files_loading {
            return;
        }
        self.files_loading = true;
        let root = self.cwd.clone();
        cx.spawn(async move |this, cx| {
            let list = cx.background_executor().spawn(async move { files::build(&root) }).await;
            let _ = this.update(cx, |this, cx| {
                this.files = Some(Arc::new(list));
                this.files_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Up/Down in the menu. Returns whether the key was consumed.
    pub(super) fn menu_move(&mut self, delta: isize, cx: &App) -> bool {
        let Some(completion) = self.completion(cx) else { return false };
        let len = completion.len();
        if len == 0 {
            return false;
        }
        self.menu_sel = (self.menu_sel as isize + delta).rem_euclid(len as isize) as usize;
        true
    }

    /// Enter/Tab in the menu: put the highlighted row into the draft. Returns whether it did.
    pub(super) fn accept_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(completion) = self.completion(cx) else { return false };
        let sel = self.menu_sel.min(completion.len().saturating_sub(1));
        match completion {
            Completion::Slash(items) => {
                let Some((name, _)) = items.get(sel) else { return false };
                let text = format!("/{name} ");
                let end = text.len();
                self.input.update(cx, |input, cx| {
                    input.set_value(text, window, cx);
                    input.set_selections(vec![(end..end, false)], cx);
                });
            }
            Completion::Mention { start, items, .. } => {
                let Some(path) = items.get(sel) else { return false };
                let insert = format!("@{path} ");
                let cursor = self.input.read(cx).cursor();
                self.input.update(cx, |input, cx| {
                    input.set_selections(vec![(start..cursor, false)], cx);
                    input.replace(insert, window, cx);
                });
            }
        }
        self.menu_sel = 0;
        cx.notify();
        true
    }

    /// Escape: closes whichever menu is open. Returns whether one was.
    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) -> bool {
        let mut closed = false;
        if self.completion(cx).is_some() {
            self.menu_dismissed = Some(self.draft(cx).0);
            closed = true;
        }
        if std::mem::take(&mut self.plus_menu) {
            closed = true;
        }
        if std::mem::take(&mut self.model_menu) {
            closed = true;
        }
        if closed {
            cx.notify();
        }
        closed
    }

    /// Tab in an empty composer takes the first suggestion.
    pub(super) fn take_first_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.input.read(cx).value().is_empty() {
            return false;
        }
        let Some(first) = self.suggestions.first().cloned() else { return false };
        self.use_suggestion(first, window, cx);
        true
    }

    pub(super) fn use_suggestion(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let end = text.len();
        self.input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.set_selections(vec![(end..end, false)], cx);
        });
        self.suggestions.clear();
        self.focus_input(window, cx);
        cx.notify();
    }

    // ---- attachments -----------------------------------------------------

    pub(super) fn attach_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plus_menu = false;
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update_in(cx, |this, window, cx| this.add_paths(paths, window, cx));
            }
        })
        .detach();
        cx.notify();
    }

    /// Pictures become attachment chips; any other file or folder becomes an `@path` mention in the draft.
    pub(super) fn add_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths {
            if attach::is_image_path(&path) {
                cx.spawn(async move |this, cx| {
                    let loaded = cx.background_executor().spawn(async move { attach::load_path(&path) }).await;
                    let _ = this.update(cx, |this, cx| this.finish_attach(loaded, cx));
                })
                .detach();
            } else {
                let shown = path.strip_prefix(&self.cwd).unwrap_or(&path).to_string_lossy().into_owned();
                let slash = if path.is_dir() && !shown.ends_with('/') { "/" } else { "" };
                let mention = format!("@{shown}{slash} ");
                self.input.update(cx, |input, cx| input.insert(mention, window, cx));
            }
        }
        self.focus_input(window, cx);
    }

    fn finish_attach(&mut self, loaded: Result<Attachment, String>, cx: &mut Context<Self>) {
        match loaded {
            Ok(a) => self.attachments.push(a),
            Err(e) => self.push_notice(e, true, cx),
        }
        cx.notify();
    }

    /// Ctrl+V with a picture or copied files on the clipboard. Returns whether it was consumed;
    /// anything else pastes as text in the usual way.
    pub(super) fn paste_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else { return false };
        let has_text = item.text().is_some_and(|t| !t.trim().is_empty());
        let mut paths = Vec::new();
        let mut image = None;
        for entry in &item.entries {
            match entry {
                ClipboardEntry::ExternalPaths(p) => paths.extend(p.paths().iter().cloned()),
                ClipboardEntry::Image(img) => image = Some(img.clone()),
                ClipboardEntry::String(_) => {}
            }
        }
        if !paths.is_empty() {
            self.add_paths(paths, window, cx);
            return true;
        }
        let Some(image) = image.filter(|_| !has_text) else { return false };
        cx.spawn(async move |this, cx| {
            let loaded = cx.background_executor().spawn(async move { attach::from_clipboard(&image) }).await;
            let _ = this.update(cx, |this, cx| this.finish_attach(loaded, cx));
        })
        .detach();
        true
    }

    // ---- suggestions and recap ---------------------------------------------

    pub(super) fn after_turn(&mut self, cx: &mut Context<Self>) {
        self.request_suggestions(cx);
        self.schedule_recap(cx);
    }

    fn turns(&self) -> Vec<assist::Turn> {
        self.items
            .iter()
            .filter_map(|item| match item {
                VItem::User { text, .. } => Some(assist::Turn { user: true, text: text.clone() }),
                VItem::Assistant { blocks } => {
                    let mut text = String::new();
                    for block in blocks {
                        match block {
                            VBlock::Text { text: t, .. } => {
                                text.push_str(t);
                                text.push('\n');
                            }
                            VBlock::Tool(tool) => text.push_str(&format!("[ran {}: {}]\n", tool.name, tool_summary(tool))),
                            VBlock::Thinking(_) => {}
                        }
                    }
                    Some(assist::Turn { user: false, text })
                }
                _ => None,
            })
            .collect()
    }

    fn request_suggestions(&mut self, cx: &mut Context<Self>) {
        let cfg = cx.global::<Config>().clone();
        if !cfg.suggestions || !self.input.read(cx).value().is_empty() {
            return;
        }
        let digest = assist::digest(&self.turns());
        if digest.is_empty() {
            return;
        }
        let generation = self.activity;
        let prompt = assist::suggestions_prompt(&digest, 3);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { assist::run(&cfg.helper_model, &prompt, Duration::from_secs(45)) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.activity != generation || this.streaming || !this.input.read(cx).value().is_empty() {
                    return;
                }
                match result {
                    Ok(reply) => {
                        this.suggestions = assist::parse_suggestions(&reply, 3);
                        cx.notify();
                    }
                    Err(error) => eprintln!("omp-ui: suggestions failed: {error}"),
                }
            });
        })
        .detach();
    }

    fn schedule_recap(&mut self, cx: &mut Context<Self>) {
        let cfg = cx.global::<Config>().clone();
        if !cfg.recap {
            return;
        }
        let generation = self.activity;
        let delay = Duration::from_secs(u64::from(cfg.recap_idle_seconds));
        self.recap_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(Some(prompt)) = this.update(cx, |this, _| this.recap_prompt(generation)) else { return };
            let result = cx.background_executor().spawn(async move { assist::run(&cfg.helper_model, &prompt, Duration::from_secs(45)) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.activity != generation {
                    return;
                }
                match result {
                    Ok(reply) => {
                        if let Some(text) = assist::clean_recap(&reply) {
                            this.push_recap(text);
                            cx.notify();
                        }
                    }
                    Err(error) => eprintln!("omp-ui: recap failed: {error}"),
                }
            });
        }));
    }

    /// The recap request, or `None` when the chat is no longer idle.
    fn recap_prompt(&self, generation: u64) -> Option<String> {
        if self.activity != generation || self.streaming || !self.dialogs.is_empty() {
            return None;
        }
        let digest = assist::digest(&self.turns());
        if digest.is_empty() {
            return None;
        }
        let task = self.state.as_ref().and_then(|s| {
            s.todo_phases.iter().flat_map(|p| p.tasks.iter()).find(|t| matches!(t.status, TodoStatus::InProgress)).map(|t| t.content.clone())
        });
        Some(assist::recap_prompt(&digest, task.as_deref()))
    }

    fn push_recap(&mut self, text: String) {
        while matches!(self.items.last(), Some(VItem::Recap { .. })) {
            self.items.pop();
        }
        self.items.push(VItem::Recap { text, label: "Recap".into() });
        self.scroll.scroll_to_bottom();
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: gpui-kit's glob exports a `test` macro that would shadow `#[test]`.
    use super::{ChatView, VItem};
    use crate::{config::Config, sessions::SessionMeta, theme};
    use gpui_kit::{TestAppContext, VisualTestContext};
    use omp_rpc::{AvailableSlashCommand, SlashCommandSource};
    use std::{path::PathBuf, sync::Arc, time::SystemTime};

    fn command(name: &str) -> AvailableSlashCommand {
        AvailableSlashCommand { name: name.into(), source: SlashCommandSource::Builtin, aliases: None, description: Some(format!("{name} command")), input: None, subcommands: None }
    }

    /// A chat resumed from an empty session file, so no omp process is started.
    fn chat(cx: &mut TestAppContext) -> (gpui_kit::Entity<ChatView>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Config::default());
            theme::install(&Config::default(), cx);
        });
        let path = std::env::temp_dir().join(format!("omp-ui-chat-test-{}.jsonl", std::process::id()));
        std::fs::write(&path, "").unwrap();
        let meta = SessionMeta { path, id: "test-session".into(), cwd: "/tmp".into(), title: "t".into(), updated: SystemTime::now() };
        let (ui_tx, _) = smol::channel::unbounded();
        let (view, cx) = cx.add_window_view(|window, cx| ChatView::new(PathBuf::from("/tmp"), Some(meta), ui_tx, window, cx));
        view.update_in(cx, |view, window, cx| {
            view.commands = vec![command("model"), command("move"), command("compact")];
            view.files = Some(Arc::new(vec!["src/main.rs".into(), "src/chat.rs".into(), "README.md".into()]));
            view.focus_input(window, cx);
        });
        (view, cx)
    }

    #[gpui_kit::test]
    fn clicked_messages_map_to_journal_entries_from_the_end(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Config::default());
            theme::install(&Config::default(), cx);
        });
        let path = std::env::temp_dir().join(format!("omp-ui-tree-test-{}.jsonl", std::process::id()));
        std::fs::write(
            &path,
            [
                r#"{"type":"message","id":"u1","parentId":null,"message":{"role":"user","content":"one"}}"#,
                r#"{"type":"message","id":"a1","parentId":"u1","message":{"role":"assistant","content":[{"type":"text","text":"x"}]}}"#,
                r#"{"type":"message","id":"u2","parentId":"a1","message":{"role":"user","content":"two"}}"#,
                r#"{"type":"message","id":"a2","parentId":"u2","message":{"role":"assistant","content":[{"type":"text","text":"y"}]}}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        let meta = SessionMeta { path: path.clone(), id: "tree".into(), cwd: "/tmp".into(), title: "t".into(), updated: SystemTime::now() };
        let (ui_tx, _) = smol::channel::unbounded();
        let (view, cx) = cx.add_window_view(|window, cx| ChatView::new(PathBuf::from("/tmp"), Some(meta), ui_tx, window, cx));
        view.update(cx, |v, _| {
            fn id(v: &ChatView, ix: usize) -> Option<String> {
                v.entry_for_item(ix).map(|e| e.id)
            }
            assert_eq!(id(v, 0).as_deref(), Some("u1"));
            assert_eq!(id(v, 2).as_deref(), Some("u2"));
            assert_eq!(id(v, 3).as_deref(), Some("a2"));
            // Rewound to just before u2 and not yet journaled: the branch ends at a1.
            v.leaf_override = Some("a1".into());
            v.items.truncate(2);
            assert_eq!(id(v, 1).as_deref(), Some("a1"));
            assert_eq!(id(v, 0).as_deref(), Some("u1"));
        });
        std::fs::remove_file(&path).ok();
    }

    #[gpui_kit::test]
    fn up_arrow_only_edits_the_last_message_from_an_empty_composer(cx: &mut TestAppContext) {
        let (view, cx) = chat(cx);
        let tried = view.update_in(cx, |v, window, cx| v.edit_last_message(window, cx));
        assert!(!tried, "no message to bring back in an empty chat");
        view.update_in(cx, |v, window, cx| {
            v.items.push(VItem::User { text: "hello".into(), images: 0, thumbs: Vec::new(), pending: true });
            assert!(!v.edit_last_message(window, cx), "a message that is not saved yet cannot be rewound");
        });
    }

    fn draft(view: &gpui_kit::Entity<ChatView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |v, cx| v.draft(cx).0)
    }

    #[gpui_kit::test]
    fn slash_menu_navigates_and_accepts_without_sending(cx: &mut TestAppContext) {
        let (view, cx) = chat(cx);
        cx.simulate_input("/mo");
        assert_eq!(view.read_with(cx, |v, cx| v.completion(cx).map(|c| c.len())), Some(2), "model and move match");
        cx.simulate_keystrokes("down enter");
        assert_eq!(draft(&view, cx), "/move ", "Down picks the second row and Enter fills it in");
        assert_eq!(view.read_with(cx, |v, _| v.items.iter().filter(|i| matches!(i, VItem::User { .. })).count()), 0, "Enter must not send the message");
    }

    #[gpui_kit::test]
    fn mention_completion_replaces_only_the_token(cx: &mut TestAppContext) {
        let (view, cx) = chat(cx);
        cx.simulate_input("look at @ma");
        cx.simulate_keystrokes("tab");
        assert_eq!(draft(&view, cx), "look at @src/main.rs ");
    }

    #[gpui_kit::test]
    fn escape_closes_the_menu_until_the_text_changes(cx: &mut TestAppContext) {
        let (view, cx) = chat(cx);
        cx.simulate_input("/m");
        assert!(view.read_with(cx, |v, cx| v.completion(cx).is_some()));
        cx.simulate_keystrokes("escape");
        assert!(view.read_with(cx, |v, cx| v.completion(cx).is_none()));
        cx.simulate_input("o");
        assert!(view.read_with(cx, |v, cx| v.completion(cx).is_some()), "typing reopens it");
    }

    #[gpui_kit::test]
    fn tab_in_an_empty_composer_takes_the_first_suggestion(cx: &mut TestAppContext) {
        let (view, cx) = chat(cx);
        view.update(cx, |v, _| v.suggestions = vec!["Run the tests".into(), "Commit it".into()]);
        cx.simulate_keystrokes("tab");
        assert_eq!(draft(&view, cx), "Run the tests");
        assert!(view.read_with(cx, |v, _| v.suggestions.is_empty()));
    }

    #[gpui_kit::test]
    fn pasting_a_picture_attaches_it_and_files_become_mentions(cx: &mut TestAppContext) {
        let (view, cx) = chat(cx);
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png)));
        cx.simulate_keystrokes("ctrl-v");
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |v, _| v.attachments.len()), 1, "an image on the clipboard becomes an attachment");
        assert_eq!(draft(&view, cx), "", "and is not pasted as text");

        view.update_in(cx, |v, window, cx| v.add_paths(vec![PathBuf::from("/tmp/notes.txt")], window, cx));
        assert_eq!(draft(&view, cx), "@notes.txt ", "a non-image file is mentioned relative to the project");
    }

    #[gpui_kit::test]
    fn activity_panel_opens_once_and_respects_the_user(cx: &mut TestAppContext) {
        use omp_rpc::{AgentSource, SubagentLifecyclePayload, SubagentLifecycleStatus};
        let (view, cx) = chat(cx);
        let payload = |id: &str, status| SubagentLifecyclePayload {
            id: id.into(),
            agent: "task".into(),
            agent_source: AgentSource::Bundled,
            status,
            index: 0,
            description: Some("Implement the skill tree".into()),
            session_file: None,
            parent_tool_call_id: None,
            detached: None,
        };
        assert!(!view.read_with(cx, |v, _| v.activity_open));
        view.update(cx, |v, cx| v.on_subagent_lifecycle(&payload("A", SubagentLifecycleStatus::Started), cx));
        assert!(view.read_with(cx, |v, _| v.activity_open), "the first subagent opens the panel");
        assert_eq!(view.read_with(cx, |v, _| v.activity_count()), 1);

        view.update(cx, |v, _| {
            v.activity_open = false;
            v.activity_touched = true;
        });
        view.update(cx, |v, cx| v.on_subagent_lifecycle(&payload("B", SubagentLifecycleStatus::Started), cx));
        assert!(!view.read_with(cx, |v, _| v.activity_open), "a panel the user closed stays closed");

        view.update(cx, |v, cx| v.on_subagent_lifecycle(&payload("A", SubagentLifecycleStatus::Completed), cx));
        assert_eq!(view.read_with(cx, |v, _| v.activity_count()), 1, "only B is still running");
    }

    #[gpui_kit::test]
    fn a_queued_prompt_taken_back_does_not_end_the_working_state(cx: &mut TestAppContext) {
        let (view, cx) = chat(cx);
        view.update(cx, |v, _| {
            v.streaming = true;
            v.prompts_in_flight = 2; // the running turn and a queued follow-up
            v.prompt_settled(); // the follow-up is removed and settles as aborted
            assert!(v.streaming, "the first turn is still running");
            v.prompt_settled();
            assert!(!v.streaming);
            v.prompt_settled(); // an extra settle never underflows
            assert_eq!(v.prompts_in_flight, 0);
        });
    }
}
