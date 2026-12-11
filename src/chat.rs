//! One conversation: transcript, composer, approvals, and the omp process behind it.

mod activity;
mod composer;
mod render;
mod tree;
mod goal;
mod search;
mod voice;
mod side;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

extern crate gpui_kit as gpui;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonRounded, ButtonVariants as _},
    h_flex,
    input::{Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, Paste, Textarea, TextareaState},
    text::{TextView, TextViewState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::*;
use omp_rpc::*;
use serde_json::Value;

use crate::{
    agent::{self, AgentMsg},
    assist,
    attach::Attachment,
    config::Config,
    subagents::Subagent,
    model::{self, Block, Item, ToolBlock, cap, one_line, tool_from_call, tool_summary},
    sessions::{self, SessionMeta},
    theme::Palette,
};

pub enum ChatEvent {
    /// The session file or title changed; the sidebar should rescan.
    SessionChanged,
    /// The answer to the one-time "enable dictation?" question.
    DictationAnswer(bool),
}

impl EventEmitter<ChatEvent> for ChatView {}

enum VBlock {
    Text { state: Entity<TextViewState>, text: String },
    Thinking(String),
    Tool(ToolBlock),
}

enum VItem {
    User { text: String, images: usize, thumbs: Vec<Arc<Image>>, pending: bool },
    Assistant { blocks: Vec<VBlock> },
    Notice { text: String, error: bool },
    /// Where things stand, written by a small model after the chat sat idle.
    Recap { text: String, label: String },
    /// A `/btw` question answered beside the conversation; never part of the session.
    Side(side::SideCard),
}

enum Dialog {
    Select { id: String, title: String, options: Vec<String>, details: Vec<String> },
    Confirm { id: String, title: String, message: String },
    Input { id: String, title: String, input: Entity<InputState> },
    Form { id: String, form: crate::form::Form, error: Option<String> },
}

impl Dialog {
    fn id(&self) -> &str {
        match self {
            Dialog::Select { id, .. } | Dialog::Confirm { id, .. } | Dialog::Input { id, .. } | Dialog::Form { id, .. } => id,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Thinking,
    Tool,
}

const PAGE: usize = 60;

pub struct ChatView {
    pub cwd: PathBuf,
    pub session_path: Option<PathBuf>,
    pub title: String,
    items: Vec<VItem>,
    history_truncated: bool,
    shown: usize,
    input: Entity<TextareaState>,
    client: Option<Arc<Client>>,
    starting: bool,
    /// Model and effort recorded in a resumed session's file, shown until omp reports its own.
    saved: Option<sessions::SavedSettings>,
    queued: Vec<(String, Vec<ImageContent>, Option<StreamingBehavior>)>,
    pub streaming: bool,
    /// Prompts omp accepted whose `prompt_result` has not arrived. A queued prompt taken back, or a
    /// slash command, must not end the "working" state of a turn that is still running.
    prompts_in_flight: usize,
    named: bool,
    /// True until the first prompt of a chat created in this app has been sent.
    is_new: bool,
    state: Option<SessionState>,
    dialogs: Vec<Dialog>,
    expanded: HashSet<String>,
    scroll: ScrollHandle,
    commands: Vec<AvailableSlashCommand>,
    models: Vec<ModelPickerRow>,
    model_menu: bool,
    /// omp quit on its own; the composer offers a restart.
    exited: bool,
    /// Index of the message whose Copy button was just pressed.
    copied: Option<usize>,
    branch: Option<String>,
    model_search: Entity<InputState>,
    model_query: String,
    /// When a press outside an open menu just closed it, so the same click on its button does not reopen it.
    menu_closed_at: Option<std::time::Instant>,
    queue: (Vec<String>, Vec<String>),
    live: Option<usize>,
    live_map: HashMap<i64, usize>,
    /// Where the active branch ends after a rewind, before the next message is journaled.
    leaf_override: Option<String>,
    /// A rewind or fork waiting for omp to start (resumed chats launch it lazily).
    pending_tree: Option<tree::TreeAction>,
    subagents: Vec<Subagent>,
    activity_open: bool,
    /// Set once the user opens or closes the activity panel themselves; it then stops opening on its own.
    activity_touched: bool,
    steer_target: Option<String>,
    steer_input: Entity<InputState>,
    goal_input: Entity<InputState>,
    /// A goal typed before omp was running (resumed chats launch it lazily).
    pending_goal: Option<String>,
    search: Option<search::Search>,
    search_anchor: ScrollAnchor,
    voice: voice::Voice,
    voice_base: String,
    voice_capture: String,
    /// The latest transcript of the capture, and how much of it a sent message already took.
    voice_heard: String,
    voice_consumed: String,
    pending_rename: Option<String>,
    stats: Option<SessionStats>,
    pending_side: Option<String>,
    /// Leading steering messages the agent already took; they can no longer be taken back.
    queue_live: usize,
    attachments: Vec<Attachment>,
    plus_menu: bool,
    /// Index of the highlighted row in the `/` or `@` menu.
    menu_sel: usize,
    /// Query the highlight belongs to; a new query resets it to the first row.
    menu_key: String,
    /// Draft text at the moment Escape closed the menu; the menu stays closed while it is unchanged.
    menu_dismissed: Option<String>,
    files: Option<Arc<Vec<String>>>,
    files_loading: bool,
    suggestions: Vec<String>,
    /// Bumped on every user action and every new turn; late helper results for an older value are dropped.
    activity: u64,
    recap_task: Option<Task<()>>,
    /// Items before this index came from disk and do not animate in.
    fresh_from: usize,
    tx: smol::channel::Sender<AgentMsg>,
    ui_tx: smol::channel::Sender<crate::ui_tools::UiRequest>,
    _pump: Task<()>,
    _sub: Subscription,
    _steer_sub: Subscription,
    _goal_sub: Subscription,
    _model_sub: Subscription,
}

impl ChatView {
    /// `meta` is `Some` for an existing session on disk, `None` for a fresh chat in `cwd`.
    pub fn new(
        cwd: PathBuf,
        meta: Option<SessionMeta>,
        ui_tx: smol::channel::Sender<crate::ui_tools::UiRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .placeholder("Describe a task or ask a question")
                .submit_on_enter(true)
        });
        let _sub = cx.subscribe_in(&input, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { secondary, shift } if !*shift => {
                let behavior = if *secondary { StreamingBehavior::FollowUp } else { StreamingBehavior::Steer };
                this.submit(behavior, window, cx);
            }
            InputEvent::Change => this.on_draft_changed(cx),
            _ => {}
        });

        let steer_input = cx.new(|cx| InputState::new(window, cx).placeholder("Message the subagent…"));
        let _steer_sub = cx.subscribe_in(&steer_input, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.send_steer(window, cx);
            }
        });

        let model_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search models"));
        let _model_sub = cx.subscribe_in(&model_search, window, |this: &mut Self, input, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                this.model_query = input.read(cx).value().trim().to_owned();
                this.load_models(cx);
            }
            InputEvent::PressEnter { .. } => this.pick_first_model(cx),
            _ => {}
        });
        let goal_input = cx.new(|cx| InputState::new(window, cx).placeholder("What should omp keep working on?"));
        let _goal_sub = cx.subscribe_in(&goal_input, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.start_goal(window, cx);
            }
        });

        let (tx, rx) = smol::channel::unbounded();
        let pump = cx.spawn_in(window, async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                if this.update_in(cx, |this, window, cx| this.on_agent(msg, window, cx)).is_err() {
                    break;
                }
            }
        });

        let branch = crate::git::branch(&cwd);
        let scroll = ScrollHandle::new();
        let mut this = Self {
            cwd,
            session_path: None,
            title: "New chat".into(),
            items: Vec::new(),
            history_truncated: false,
            shown: PAGE,
            input,
            client: None,
            starting: false,
            saved: None,
            queued: Vec::new(),
            streaming: false,
            prompts_in_flight: 0,
            named: false,
            is_new: meta.is_none(),
            state: None,
            dialogs: Vec::new(),
            expanded: HashSet::new(),
            scroll: scroll.clone(),
            commands: Vec::new(),
            models: Vec::new(),
            model_menu: false,
            exited: false,
            copied: None,
            branch,
            model_search,
            model_query: String::new(),
            menu_closed_at: None,
            queue: (Vec::new(), Vec::new()),
            live: None,
            live_map: HashMap::new(),
            leaf_override: None,
            pending_tree: None,
            subagents: Vec::new(),
            activity_open: false,
            activity_touched: false,
            steer_target: None,
            steer_input,
            goal_input,
            pending_goal: None,
            search: None,
            search_anchor: ScrollAnchor::for_handle(scroll.clone()),
            voice: voice::Voice::Idle,
            voice_base: String::new(),
            voice_capture: String::new(),
            voice_heard: String::new(),
            voice_consumed: String::new(),
            pending_rename: None,
            stats: None,
            pending_side: None,
            queue_live: 0,
            attachments: Vec::new(),
            plus_menu: false,
            menu_sel: 0,
            menu_key: String::new(),
            menu_dismissed: None,
            files: None,
            files_loading: false,
            suggestions: Vec::new(),
            activity: 0,
            recap_task: None,
            fresh_from: 0,
            tx,
            ui_tx,
            _pump: pump,
            _sub,
            _steer_sub,
            _goal_sub,
            _model_sub,
        };
        match meta {
            Some(meta) => {
                this.title = meta.title.clone();
                this.session_path = Some(meta.path.clone());
                this.named = true;
                this.saved = Some(sessions::saved_settings(&meta.path));
                let history = sessions::load_history(&meta.path);
                this.history_truncated = history.truncated;
                for item in history.items {
                    let view = this.to_view(item, cx);
                    this.items.push(view);
                }
                if let Some((text, at)) = sessions::last_recap(&meta.id) {
                    let ago = sessions::relative_time(std::time::UNIX_EPOCH + std::time::Duration::from_secs(at.max(0) as u64));
                    this.items.push(VItem::Recap { text, label: format!("Recap, {ago} ago") });
                }
                if let Some(reply) = history.prediction {
                    this.suggestions = assist::parse_suggestions(&reply, 3);
                }
                this.fresh_from = this.items.len();
                this.scroll.scroll_to_bottom();
            }
            None => this.start(cx),
        }
        this
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut App) {
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    // ---- process lifecycle -------------------------------------------------

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.client.is_some() || self.starting {
            return;
        }
        self.starting = true;
        agent::start(self.cwd.clone(), self.session_path.clone(), cx.global::<Config>().approval_mode.clone(), cx.global::<Config>().dictation, crate::ui_tools::tools(self.ui_tx.clone()), self.tx.clone());
    }

    fn on_agent(&mut self, msg: AgentMsg, window: &mut Window, cx: &mut Context<Self>) {
        match msg {
            AgentMsg::Started(client) => {
                self.starting = false;
                self.exited = false;
                self.client = Some(client.clone());
                self.refresh_state(cx);
                self.load_models(cx);
                self.load_commands(cx);
                self.init_subagents(cx);
                if let Some(name) = self.pending_rename.take() {
                    self.rename(name, cx);
                }
                if let Some(question) = self.pending_side.take() {
                    self.ask_side(question, cx);
                }
                if let Some(objective) = self.pending_goal.take() {
                    self.goal_op(GoalOp::Create, Some(objective), cx);
                }
                if let Some(action) = self.pending_tree.take() {
                    self.run_tree_action(action, window, cx);
                }
                for (text, images, behavior) in std::mem::take(&mut self.queued) {
                    self.send_prompt(text, images, behavior, cx);
                }
            }
            AgentMsg::Failed(error) => {
                self.starting = false;
                self.queued.clear();
                self.push_notice(format!("Could not start omp: {error}"), true, cx);
            }
            AgentMsg::Closed => {
                self.client = None;
                self.streaming = false;
                self.prompts_in_flight = 0;
                self.starting = false;
                self.exited = true;
            }
            AgentMsg::Event(Event::Notification(n)) => self.on_notification(n, window, cx),
            AgentMsg::Event(_) => {}
        }
        cx.notify();
    }

    /// The slash-command catalog. omp also pushes it, but a push can arrive before we listen, and a
    /// resumed chat has no omp running yet, so ask for it explicitly once started.
    fn load_commands(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { client.call(&GetAvailableCommandsCommand {}) }).await;
            if let Ok(commands) = result {
                let _ = this.update(cx, |this, cx| {
                    this.commands = commands;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_state(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { client.call(&GetStateCommand {}) }).await;
            if let Ok(state) = result {
                let _ = this.update(cx, |this, cx| {
                    let first = this.session_path.is_none();
                    if let Some(file) = &state.session_file {
                        this.session_path = Some(PathBuf::from(file));
                    }
                    if let Some(name) = &state.session_name {
                        this.title = name.clone();
                    }
                    this.state = Some(state);
                    this.branch = crate::git::branch(&this.cwd);
                    this.maybe_open_activity();
                    if this.activity_open {
                        this.refresh_stats(cx);
                    }
                    if first && this.session_path.is_some() {
                        cx.emit(ChatEvent::SessionChanged);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn set_model(&mut self, provider: String, id: String, cx: &mut Context<Self>) {
        self.model_menu = false;
        let command = SetModelCommand { provider, model_id: id, thinking_level: None, role: None };
        self.call_bg(command, cx, |this, _, cx| {
            this.refresh_state(cx);
            this.load_models(cx);
        });
        cx.notify();
    }

    fn pick_first_model(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.models.first() {
            let (provider, id) = (row.provider.clone(), row.id.clone());
            self.set_model(provider, id, cx);
        }
    }

    pub(super) fn set_effort(&mut self, level: ConfiguredThinkingLevel, cx: &mut Context<Self>) {
        self.call_bg(SetThinkingLevelCommand { level }, cx, |this, _, cx| {
            this.refresh_state(cx);
            this.load_models(cx);
        });
    }

    /// Opens or closes a composer menu. A press outside the open menu has already closed it by the time its
    /// button's click arrives; that click must not bring it straight back.
    pub(super) fn toggle_menu(&mut self, model: bool, window: &mut Window, cx: &mut Context<Self>) {
        let just_closed = self.menu_closed_at.take().is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(400));
        let open = if model { self.model_menu } else { self.plus_menu };
        self.plus_menu = false;
        self.model_menu = false;
        if !open && !just_closed {
            if model {
                self.model_menu = true;
                self.model_query.clear();
                self.model_search.update(cx, |input, cx| input.set_value("", window, cx));
                self.load_models(cx);
                let handle = self.model_search.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            } else {
                self.plus_menu = true;
            }
        }
        cx.notify();
    }

    /// A press landed outside an open menu.
    pub(super) fn dismiss_menus_on_press(&mut self, cx: &mut Context<Self>) {
        if self.plus_menu || self.model_menu {
            self.plus_menu = false;
            self.model_menu = false;
            self.menu_closed_at = Some(std::time::Instant::now());
            cx.notify();
        }
    }

    fn load_models(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let query = Some(self.model_query.clone()).filter(|q| !q.is_empty());
        cx.spawn(async move |this, cx| {
            let asked = query.clone();
            let result = cx
                .background_executor()
                .spawn(async move { client.call(&GetModelPickerCommand { query, limit: Some(60) }) })
                .await;
            if let Ok(picker) = result {
                let _ = this.update(cx, |this, cx| {
                    // Answers can arrive out of order while typing; only the one for the current text counts.
                    if asked.unwrap_or_default() == this.model_query {
                        this.models = picker.rows;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn call_bg<C>(&self, command: C, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, Result<C::Output, Error>, &mut Context<Self>) + 'static)
    where
        C: Command + Send + 'static,
        C::Output: Send + 'static,
    {
        let Some(client) = self.client.clone() else { return };
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { client.call(&command) }).await;
            let _ = this.update(cx, |this, cx| then(this, result, cx));
        })
        .detach();
    }

    // ---- sending -----------------------------------------------------------

    fn submit(&mut self, behavior: StreamingBehavior, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let text = text.trim().to_owned();
        if text.is_empty() && self.attachments.is_empty() {
            return;
        }
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(question) = side::question(&text) {
            let question = question.to_owned();
            self.ask_side(question, cx);
            return;
        }
        let attachments = std::mem::take(&mut self.attachments);
        self.send_message(text, attachments, behavior, cx);
    }

    pub fn send_text(&mut self, text: String, behavior: StreamingBehavior, cx: &mut Context<Self>) {
        if let Some(question) = side::question(&text) {
            let question = question.to_owned();
            self.ask_side(question, cx);
            return;
        }
        self.send_message(text, Vec::new(), behavior, cx);
    }

    fn send_message(&mut self, text: String, attachments: Vec<Attachment>, behavior: StreamingBehavior, cx: &mut Context<Self>) {
        let text = if text.is_empty() { "See the attached image.".to_owned() } else { text };
        let behavior = self.streaming.then_some(behavior);
        let thumbs = attachments.iter().map(|a| a.preview.clone()).collect::<Vec<_>>();
        let images = attachments.iter().map(Attachment::to_content).collect::<Vec<_>>();
        self.suggestions.clear();
        self.activity += 1;
        self.recap_task = None;
        self.leaf_override = None;
        self.voice_checkpoint();
        self.items.push(VItem::User { text: text.clone(), images: thumbs.len(), thumbs, pending: true });
        self.scroll.scroll_to_bottom();
        if !self.named {
            self.named = true;
            self.title = one_line(&text, 60);
        }
        if self.client.is_some() {
            self.send_prompt(text, images, behavior, cx);
        } else {
            self.queued.push((text, images, behavior));
            self.start(cx);
        }
        cx.notify();
    }

    fn send_prompt(&mut self, text: String, images: Vec<ImageContent>, behavior: Option<StreamingBehavior>, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.is_new) {
            let name = one_line(&text, 60);
            self.call_bg(SetSessionNameCommand { name }, cx, |this, _, cx| {
                cx.emit(ChatEvent::SessionChanged);
                this.refresh_state(cx);
            });
        }
        self.streaming = true;
        self.prompts_in_flight += 1;
        let images = (!images.is_empty()).then_some(images);
        self.call_bg(PromptCommand { message: text, images, streaming_behavior: behavior }, cx, |this, result, cx| match result {
            Err(error) => {
                this.prompt_settled();
                this.push_notice(format!("Prompt failed: {error}"), true, cx);
            }
            // Handled locally (a slash command): no turn runs and no `prompt_result` follows.
            Ok(ack) if ack.agent_invoked == Some(false) => this.prompt_settled(),
            Ok(_) => {}
        });
    }

    /// One prompt finished one way or another; "working" ends when none are left.
    fn prompt_settled(&mut self) {
        self.prompts_in_flight = self.prompts_in_flight.saturating_sub(1);
        if self.prompts_in_flight == 0 {
            self.streaming = false;
        }
    }

    fn abort(&mut self, cx: &mut Context<Self>) {
        self.call_bg(AbortCommand {}, cx, |_, _, _| {});
    }

    // ---- inbound events ----------------------------------------------------

    fn on_notification(&mut self, n: RpcNotification, window: &mut Window, cx: &mut Context<Self>) {
        match n {
            RpcNotification::RpcAgentEvent(event) => self.on_agent_event(event, cx),
            RpcNotification::PromptResult(result) => {
                self.prompt_settled();
                let completed = matches!(result.status, PromptStatus::Completed);
                if let Some(error) = result.error {
                    self.push_notice(error.message, true, cx);
                }
                self.refresh_state(cx);
                if completed && !self.streaming && !window.is_window_active() && cx.global::<Config>().notifications {
                    let body = self.last_reply_line().unwrap_or_else(|| "Finished.".into());
                    crate::notify::send(&self.title, &body);
                }
                if completed {
                    // The session file exists by now, and its title or modified time changed.
                    cx.emit(ChatEvent::SessionChanged);
                    self.after_turn(cx);
                }
            }
            RpcNotification::SessionSettled(_) => self.refresh_state(cx),
            RpcNotification::DictationState(e) => self.on_dictation_state(e, cx),
            RpcNotification::DictationTranscript(e) => self.on_dictation_transcript(e, window, cx),
            RpcNotification::DictationEnd(e) => self.on_dictation_end(e, window, cx),
            RpcNotification::BtwRecord(e) => self.on_btw_record(e.record, cx),
            RpcNotification::BtwDelta(e) => self.on_btw_delta(&e.record_id, &e.delta, cx),
            RpcNotification::SubagentLifecycle(e) => self.on_subagent_lifecycle(&e.payload, cx),
            RpcNotification::SubagentProgress(e) => self.on_subagent_progress(&e.payload, cx),
            RpcNotification::ExtensionUiRequest(request) => self.on_ui_request(request, window, cx),
            RpcNotification::AvailableCommandsUpdate(update) => self.commands = update.commands,
            RpcNotification::SessionInfoUpdate(info) => {
                if let Some(title) = info.title.filter(|t| !t.is_empty()) {
                    self.title = title;
                    cx.emit(ChatEvent::SessionChanged);
                }
            }
            RpcNotification::CommandOutput(out) => self.push_notice(out.text, false, cx),
            RpcNotification::ConfigUpdate(_) => self.refresh_state(cx),
            _ => {}
        }
    }

    fn on_agent_event(&mut self, event: RpcAgentEvent, cx: &mut Context<Self>) {
        match event {
            RpcAgentEvent::AgentStart(_) => {
                self.streaming = true;
                self.suggestions.clear();
                self.activity += 1;
                self.recap_task = None;
            }
            RpcAgentEvent::AgentEnd(end) => {
                if end.is_terminal == Some(true) {
                    self.streaming = false;
                }
            }
            RpcAgentEvent::MessageStart(e) => {
                if matches!(e.message, AgentMessage::Assistant(_)) {
                    self.live = Some(self.items.len());
                    self.live_map.clear();
                    self.items.push(VItem::Assistant { blocks: Vec::new() });
                }
            }
            RpcAgentEvent::MessageUpdate(e) => self.on_assistant_event(e.assistant_message_event, cx),
            RpcAgentEvent::MessageEnd(e) => {
                let value = serde_json::to_value(&e.message).unwrap_or(Value::Null);
                match e.message {
                    AgentMessage::Assistant(_) => self.finish_assistant(&value, cx),
                    AgentMessage::ToolResult(_) => {
                        if let model::Parsed::ToolResult { id, text, is_error, diff } = model::parse_message(&value) {
                            self.attach_result(&id, Some(text), is_error, diff);
                        }
                    }
                    AgentMessage::User(_) => {
                        if let model::Parsed::Item(Item::User { text, images }) = model::parse_message(&value) {
                            let mut echoed = false;
                            for item in self.items.iter_mut().rev() {
                                if let VItem::User { text: t, pending, .. } = item {
                                    if *pending && *t == text {
                                        *pending = false;
                                        echoed = true;
                                    }
                                    break;
                                }
                            }
                            if !echoed {
                                self.items.push(VItem::User { text, images, thumbs: Vec::new(), pending: false });
                            }
                        }
                    }
                    _ => {}
                }
            }
            RpcAgentEvent::ToolExecutionStart(e) => {
                if let Some(tool) = self.find_tool(&e.tool_call_id) {
                    tool.running = true;
                    if tool.args.is_null() {
                        tool.args = e.args.unwrap_or(Value::Null);
                    }
                    if tool.intent.is_none() {
                        tool.intent = e.intent;
                    }
                }
            }
            RpcAgentEvent::ToolExecutionEnd(e) => {
                let text = e.result.as_ref().map(result_text);
                let diff = model::diff_of(e.result.as_ref().and_then(|r| r.get("details")));
                if e.tool_name == "todo" {
                    self.refresh_state(cx);
                }
                if let Some(tool) = self.find_tool(&e.tool_call_id) {
                    tool.running = false;
                    tool.is_error = e.is_error.unwrap_or(false);
                    if tool.result.is_none() {
                        tool.result = text;
                    }
                    if tool.diff.is_none() {
                        tool.diff = diff;
                    }
                }
            }
            RpcAgentEvent::GoalUpdated(_) => self.refresh_state(cx),
            RpcAgentEvent::QueueUpdate(q) => {
                self.queue = (q.steering, q.follow_up);
                self.queue_live = q.live_steered.max(0) as usize;
            }
            RpcAgentEvent::Notice(n) => {
                let error = matches!(n.level, NotifyType::Error);
                self.push_notice(n.message, error, cx);
            }
            RpcAgentEvent::AutoRetryStart(r) => {
                self.push_notice(format!("Retrying ({}/{}): {}", r.attempt, r.max_attempts, one_line(&r.error_message, 140)), false, cx)
            }
            RpcAgentEvent::AutoCompactionStart(_) => self.push_notice("Compacting context…".into(), false, cx),
            _ => {}
        }
        if self.streaming {
            self.scroll.scroll_to_bottom();
        }
    }

    fn on_assistant_event(&mut self, event: AssistantMessageEvent, cx: &mut Context<Self>) {
        match event {
            AssistantMessageEvent::TextStart(e) => {
                self.ensure_block(e.content_index.unwrap_or(0), Kind::Text, cx);
            }
            AssistantMessageEvent::TextDelta(e) => {
                let delta = e.delta.unwrap_or_default();
                if let Some((item, block)) = self.ensure_block(e.content_index.unwrap_or(0), Kind::Text, cx) {
                    if let Some(VItem::Assistant { blocks }) = self.items.get_mut(item) {
                        if let Some(VBlock::Text { state, text }) = blocks.get_mut(block) {
                            text.push_str(&delta);
                            state.update(cx, |s, cx| s.push_str(&delta, cx));
                        }
                    }
                }
            }
            AssistantMessageEvent::ThinkingStart(e) => {
                self.ensure_block(e.content_index.unwrap_or(0), Kind::Thinking, cx);
            }
            AssistantMessageEvent::ThinkingDelta(e) => {
                let delta = e.delta.unwrap_or_default();
                if let Some((item, block)) = self.ensure_block(e.content_index.unwrap_or(0), Kind::Thinking, cx) {
                    if let Some(VItem::Assistant { blocks }) = self.items.get_mut(item) {
                        if let Some(VBlock::Thinking(text)) = blocks.get_mut(block) {
                            text.push_str(&delta);
                        }
                    }
                }
            }
            AssistantMessageEvent::ToolcallStart(e) => {
                self.ensure_block(e.content_index.unwrap_or(0), Kind::Tool, cx);
            }
            AssistantMessageEvent::ToolcallEnd(e) => {
                let call = e.tool_call.and_then(|c| serde_json::to_value(&c).ok()).map(|v| tool_from_call(&v));
                if let (Some(call), Some((item, block))) = (call, self.ensure_block(e.content_index.unwrap_or(0), Kind::Tool, cx)) {
                    if let Some(VItem::Assistant { blocks }) = self.items.get_mut(item) {
                        if let Some(VBlock::Tool(slot)) = blocks.get_mut(block) {
                            *slot = ToolBlock { running: true, ..call };
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Finds or creates the block for a stream `contentIndex` in the live assistant item.
    fn ensure_block(&mut self, content_index: i64, kind: Kind, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let item = match self.live {
            Some(i) => i,
            None => {
                self.live = Some(self.items.len());
                self.live_map.clear();
                self.items.push(VItem::Assistant { blocks: Vec::new() });
                self.items.len() - 1
            }
        };
        if let Some(&block) = self.live_map.get(&content_index) {
            return Some((item, block));
        }
        let new_block = match kind {
            Kind::Text => VBlock::Text { state: cx.new(|cx| TextViewState::markdown("", cx)), text: String::new() },
            Kind::Thinking => VBlock::Thinking(String::new()),
            Kind::Tool => VBlock::Tool(ToolBlock {
                id: String::new(),
                name: "…".into(),
                intent: None,
                args: Value::Null,
                result: None,
                diff: None,
                is_error: false,
                running: true,
            }),
        };
        let VItem::Assistant { blocks } = self.items.get_mut(item)? else { return None };
        blocks.push(new_block);
        let idx = blocks.len() - 1;
        self.live_map.insert(content_index, idx);
        Some((item, idx))
    }

    /// Replace streamed blocks with the authoritative final message, keeping tool state.
    fn finish_assistant(&mut self, value: &Value, cx: &mut Context<Self>) {
        let Some(item_idx) = self.live.take() else { return };
        self.live_map.clear();
        let model::Parsed::Item(Item::Assistant { blocks: finals, .. }) = model::parse_message(value) else { return };
        let mut old: Vec<VBlock> = match self.items.get_mut(item_idx) {
            Some(VItem::Assistant { blocks }) => std::mem::take(blocks),
            _ => return,
        };
        let mut merged = Vec::with_capacity(finals.len());
        for (i, block) in finals.into_iter().enumerate() {
            let prior = (i < old.len()).then(|| std::mem::replace(&mut old[i], VBlock::Thinking(String::new())));
            merged.push(match (block, prior) {
                (Block::Text(t), Some(VBlock::Text { state, text })) => {
                    if text != t {
                        state.update(cx, |s, cx| s.set_text(&t, cx));
                    }
                    VBlock::Text { state, text: t }
                }
                (Block::Text(t), _) => {
                    let state = cx.new(|cx| TextViewState::markdown(&t, cx));
                    VBlock::Text { state, text: t }
                }
                (Block::Thinking(t), _) => VBlock::Thinking(t),
                (Block::Tool(tool), Some(VBlock::Tool(prev))) if prev.id == tool.id => {
                    ToolBlock { result: prev.result, diff: prev.diff, is_error: prev.is_error, running: prev.running, ..tool }.into_vblock()
                }
                (Block::Tool(tool), _) => ToolBlock { running: true, ..tool }.into_vblock(),
            });
        }
        if let Some(VItem::Assistant { blocks }) = self.items.get_mut(item_idx) {
            *blocks = merged;
        }
    }

    fn find_tool(&mut self, id: &str) -> Option<&mut ToolBlock> {
        for item in self.items.iter_mut().rev() {
            if let VItem::Assistant { blocks } = item {
                for block in blocks.iter_mut() {
                    if let VBlock::Tool(tool) = block {
                        if tool.id == id {
                            return Some(tool);
                        }
                    }
                }
            }
        }
        None
    }

    fn attach_result(&mut self, id: &str, text: Option<String>, is_error: bool, diff: Option<String>) {
        if let Some(tool) = self.find_tool(id) {
            tool.result = text;
            if diff.is_some() {
                tool.diff = diff;
            }
            tool.is_error = is_error;
            tool.running = false;
        }
    }

    fn push_notice(&mut self, text: String, error: bool, _cx: &mut Context<Self>) {
        self.items.push(VItem::Notice { text, error });
    }

    fn to_view(&self, item: Item, cx: &mut Context<Self>) -> VItem {
        match item {
            Item::User { text, images } => VItem::User { text, images, thumbs: Vec::new(), pending: false },
            Item::Notice { text, error } => VItem::Notice { text, error },
            Item::Assistant { blocks, .. } => VItem::Assistant {
                blocks: blocks
                    .into_iter()
                    .map(|b| match b {
                        Block::Text(t) => {
                            let state = cx.new(|cx| TextViewState::markdown(&t, cx));
                            VBlock::Text { state, text: t }
                        }
                        Block::Thinking(t) => VBlock::Thinking(t),
                        Block::Tool(t) => VBlock::Tool(t),
                    })
                    .collect(),
            },
        }
    }

    // ---- dialogs -----------------------------------------------------------

    fn on_ui_request(&mut self, request: ExtensionUiRequest, window: &mut Window, cx: &mut Context<Self>) {
        // Dialog inputs need a window; they are created lazily by the render pass
        // for text-entry kinds, so here only plain data is stored.
        if !window.is_window_active() && cx.global::<Config>().notifications {
            let title = match &request {
                ExtensionUiRequest::Select(r) => Some(r.title.clone()),
                ExtensionUiRequest::Confirm(r) => Some(r.title.clone()),
                ExtensionUiRequest::Input(r) => Some(r.title.clone()),
                ExtensionUiRequest::Editor(r) => Some(r.title.clone()),
                _ => None,
            };
            if let Some(title) = title {
                crate::notify::send(&self.title, &format!("Needs you: {title}"));
            }
        }
        match request {
            ExtensionUiRequest::Select(r) => self.dialogs.push(Dialog::Select {
                id: r.id,
                title: r.title,
                details: r
                    .option_details
                    .map(|d| d.into_iter().map(|x| x.description.unwrap_or_default()).collect())
                    .unwrap_or_default(),
                options: r.options,
            }),
            ExtensionUiRequest::Confirm(r) => self.dialogs.push(Dialog::Confirm { id: r.id, title: r.title, message: r.message }),
            ExtensionUiRequest::Input(r) => {
                let masked = r.secret.unwrap_or(false);
                let placeholder = r.placeholder.unwrap_or_default();
                let input = cx.new(|cx| InputState::new(window, cx).masked(masked).placeholder(placeholder));
                self.dialogs.push(Dialog::Input { id: r.id, title: r.title, input });
            }
            ExtensionUiRequest::Editor(r) => {
                let prefill = r.prefill.unwrap_or_default();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(prefill));
                self.dialogs.push(Dialog::Input { id: r.id, title: r.title, input });
            }
            ExtensionUiRequest::Form(r) => {
                let form = crate::form::parse(&r.html, &mut crate::form::Builders { window, cx: &mut *cx });
                self.dialogs.push(Dialog::Form { id: r.id, form, error: None });
            }
            ExtensionUiRequest::Cancel(c) => {
                self.dialogs.retain(|d| d.id() != c.target_id);
            }
            ExtensionUiRequest::Notify(n) => self.push_notice(n.message, false, cx),
            ExtensionUiRequest::OpenUrl(r) => cx.open_url(&r.url),
            _ => {}
        }
    }

    fn reply(&mut self, response: ExtensionUiResponse) {
        if let Some(client) = &self.client {
            let _ = client.send(&RpcInbound::ExtensionUiResponse(response));
        }
    }

    fn answer_value(&mut self, id: &str, value: String) {
        self.dialogs.retain(|d| d.id() != id);
        self.reply(ExtensionUiResponse::ValueUiResponse(ValueUiResponse { id: id.to_owned(), value }));
    }

    fn answer_confirm(&mut self, id: &str, confirmed: bool) {
        self.dialogs.retain(|d| d.id() != id);
        self.reply(ExtensionUiResponse::ConfirmUiResponse(ConfirmUiResponse { id: id.to_owned(), confirmed }));
    }

    fn answer_cancel(&mut self, id: &str) {
        self.dialogs.retain(|d| d.id() != id);
        self.reply(ExtensionUiResponse::CancelUiResponse(CancelUiResponse { id: id.to_owned(), cancelled: LitTrue, timed_out: None }));
    }

    fn form_act(&mut self, id: &str, node: usize, choice: usize) {
        if let Some(Dialog::Form { form, error, .. }) = self.dialogs.iter_mut().find(|d| d.id() == id) {
            form.act(node, choice);
            *error = None;
        }
    }

    fn form_submit(&mut self, id: &str, cx: &mut Context<Self>) {
        let outcome = match self.dialogs.iter().find(|d| d.id() == id) {
            Some(Dialog::Form { form, .. }) => form.collect(cx),
            _ => return,
        };
        match outcome {
            Ok(data) => {
                self.dialogs.retain(|d| d.id() != id);
                self.reply(ExtensionUiResponse::DataUiResponse(DataUiResponse { id: id.to_owned(), data }));
            }
            Err(message) => {
                if let Some(Dialog::Form { error, .. }) = self.dialogs.iter_mut().find(|d| d.id() == id) {
                    *error = Some(message);
                }
            }
        }
    }
}

trait IntoVBlock {
    fn into_vblock(self) -> VBlock;
}

impl IntoVBlock for ToolBlock {
    fn into_vblock(self) -> VBlock {
        VBlock::Tool(self)
    }
}

fn result_text(result: &Value) -> String {
    if let Some(parts) = result.get("content").and_then(Value::as_array) {
        let text: Vec<&str> = parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect();
        if !text.is_empty() {
            return cap(&text.join("\n"));
        }
    }
    match result {
        Value::String(s) => cap(s),
        Value::Null => String::new(),
        other => cap(&serde_json::to_string_pretty(other).unwrap_or_default()),
    }
}

/// What the Connections sheet needs from a chat.
impl ChatView {
    /// First line of the newest assistant message's text, for a notification.
    fn last_reply_line(&self) -> Option<String> {
        self.items.iter().rev().find_map(|item| match item {
            VItem::Assistant { blocks } => blocks.iter().rev().find_map(|b| match b {
                VBlock::Text { text, .. } if !text.trim().is_empty() => Some(text.trim().lines().next().unwrap_or("").to_owned()),
                _ => None,
            }),
            _ => None,
        })
    }

    /// Whether the agent is mid-turn.
    pub fn working(&self) -> bool {
        self.streaming
    }

    /// Starts omp again after it quit, resuming this session.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.exited = false;
        self.start(cx);
        cx.notify();
    }

    /// Nothing has been said in this chat yet.
    pub fn is_blank(&self) -> bool {
        self.items.is_empty()
    }

    pub fn notice(&mut self, text: String, cx: &mut Context<Self>) {
        self.push_notice(text, false, cx);
    }

    /// Names the session (omp rewrites the file header, which the sidebar reads).
    pub fn rename(&mut self, name: String, cx: &mut Context<Self>) {
        self.title = name.clone();
        self.named = true;
        if self.client.is_none() {
            self.pending_rename = Some(name);
            self.start(cx);
            cx.notify();
            return;
        }
        self.call_bg(SetSessionNameCommand { name }, cx, |this, result, cx| match result {
            Ok(_) => cx.emit(ChatEvent::SessionChanged),
            Err(error) => this.push_notice(format!("Could not rename: {error}"), true, cx),
        });
        cx.notify();
    }

    /// Launches omp if this chat has no process yet.
    pub fn ensure_started(&mut self, cx: &mut Context<Self>) {
        self.start(cx);
    }

    /// Hands the omp process over to be shut down; the chat is going away.
    pub fn take_client(&mut self) -> Option<Arc<Client>> {
        self.client.take()
    }

    pub fn client(&self) -> Option<Arc<Client>> {
        self.client.clone()
    }

    /// Skills omp offers as slash commands: (command name, description).
    pub fn skills(&self) -> Vec<(String, String)> {
        self.commands
            .iter()
            .filter(|c| matches!(c.source, SlashCommandSource::Skill))
            .map(|c| (c.name.clone(), c.description.clone().unwrap_or_default()))
            .collect()
    }

    /// Slash commands omp offers (name without the slash, description).
    pub fn slash_commands(&self) -> Vec<(String, String)> {
        self.commands.iter().map(|c| (c.name.clone(), c.description.clone().unwrap_or_default())).collect()
    }

    pub fn toggle_activity(&mut self, cx: &mut Context<Self>) {
        self.activity_open = !self.activity_open;
        self.activity_touched = true;
        if self.activity_open {
            self.refresh_stats(cx);
        }
        cx.notify();
    }

    pub fn cwd(&self) -> &std::path::Path {
        &self.cwd
    }

    /// Starts an OAuth login for `provider`. The browser opens, and any prompt omp raises
    /// appears in this chat.
    pub fn login(&mut self, provider: String, name: String, cx: &mut Context<Self>) {
        self.push_notice(format!("Signing in to {name}… finish in the browser; omp may ask for a code here."), false, cx);
        self.call_bg(LoginCommand { provider_id: provider }, cx, move |this, result, cx| match result {
            Ok(_) => this.push_notice(format!("Signed in to {name}."), false, cx),
            Err(error) => this.push_notice(format!("Sign-in to {name} failed: {error}"), true, cx),
        });
    }

    /// Puts `text` in the composer (replacing a draft) and focuses it.
    pub fn set_draft(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let end = text.len();
        self.input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.set_selections(vec![(end..end, false)], cx);
        });
        self.focus_input(window, cx);
    }
}
