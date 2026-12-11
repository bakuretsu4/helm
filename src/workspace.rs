//! Window root: session sidebar, active conversation, and the backdrop layer.

use std::{collections::HashSet, path::PathBuf};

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

use crate::{
    backdrop::BackdropView,
    chat::{ChatEvent, ChatView},
    config::{BUILTIN_ASCII, Backdrop, Config},
    palette::PaletteAction,
    sessions::{self, SessionMeta},
    theme::{self, Palette},
    ui_tools::{Op, Reply, UiRequest},
};

actions!(omp_ui, [CycleBackdrop, NewChat, OpenSettings, OpenPalette, FindInChat, Dismiss, CloseChat, NextChat, PrevChat, Chat1, Chat2, Chat3, Chat4, Chat5, Chat6, Chat7, Chat8, Chat9]);

/// Drag markers: the sidebar's right edge and the Activity panel's left edge are resize handles.
#[derive(Clone)]
pub struct SidebarDrag;
#[derive(Clone)]
pub struct ActivityDrag;

/// What follows the pointer while dragging a handle: nothing.
struct NoGhost;

impl Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A thin strip on a panel's edge that can be dragged to resize it. `edge_right` puts it on the right edge of
/// its (relatively positioned) parent, otherwise on the left.
pub fn resize_handle<T: Clone + 'static>(id: &'static str, marker: T, edge_right: bool, accent: Hsla) -> impl IntoElement {
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(7.))
        .when(edge_right, |d| d.right(px(-3.)))
        .when(!edge_right, |d| d.left(px(-3.)))
        .cursor_col_resize()
        .hover(move |s| s.bg(Hsla { a: 0.35, ..accent }))
        .on_drag(marker, |_, _, _, cx| cx.new(|_| NoGhost))
}

/// Escape closes whatever is on top. Menus and the find bar belong to the chat, which handles `Dismiss`
/// itself; a sheet or dialog is closed here, whatever has the focus, when nothing nearer took the key.
pub fn bind_dismiss(cx: &mut App) {
    cx.on_action(|_: &Dismiss, cx| {
        // The window is being updated while its key event dispatches, so close after it is done.
        cx.defer(|cx| {
            // The app has one window; `active_window` can be empty while the compositor has not focused it.
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, cx| {
                    if window.has_active_dialog(cx) {
                        window.close_dialog(cx);
                    } else if window.has_active_sheet(cx) {
                        window.close_sheet(cx);
                    }
                });
            }
        });
    });
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-b", CycleBackdrop, None),
        KeyBinding::new("ctrl-n", NewChat, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("ctrl-k", OpenPalette, None),
        KeyBinding::new("ctrl-w", CloseChat, None),
        KeyBinding::new("ctrl-tab", NextChat, None),
        KeyBinding::new("ctrl-shift-tab", PrevChat, None),
        KeyBinding::new("alt-1", Chat1, None),
        KeyBinding::new("alt-2", Chat2, None),
        KeyBinding::new("alt-3", Chat3, None),
        KeyBinding::new("alt-4", Chat4, None),
        KeyBinding::new("alt-5", Chat5, None),
        KeyBinding::new("alt-6", Chat6, None),
        KeyBinding::new("alt-7", Chat7, None),
        KeyBinding::new("alt-8", Chat8, None),
        KeyBinding::new("alt-9", Chat9, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("ctrl-f", FindInChat, None),
    ]);
}

fn entry(label: &str, hint: &str, action: PaletteAction) -> crate::palette::Entry {
    crate::palette::Entry { label: label.to_owned(), hint: hint.to_owned(), action }
}

#[derive(Clone, Copy)]
enum PanelEdge {
    Sidebar,
    Activity,
}

const GROUP_LIMIT: usize = 8;
/// Sidebar group key of pinned chats; not a real path.
const PINNED: &str = "\u{0}pinned";

pub struct Workspace {
    config: Config,
    sessions: Vec<SessionMeta>,
    chats: Vec<Entity<ChatView>>,
    active: usize,
    filter: Entity<InputState>,
    backdrop: Entity<BackdropView>,
    backdrop_ix: usize,
    expanded_groups: HashSet<String>,
    pins: std::collections::BTreeSet<String>,
    /// Chats that finished working while another chat was in front; cleared when that chat is shown.
    finished_unseen: HashSet<EntityId>,
    /// Bumped by every change worth remembering; a save waits for it to hold still.
    state_gen: u64,
    launch_cwd: PathBuf,
    ui_tx: smol::channel::Sender<UiRequest>,
    _ui_pump: Task<()>,
    _subs: Vec<Subscription>,
}

impl Workspace {
    pub fn new(config: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search chats"));
        let sub = cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let backdrop = cx.new(|cx| BackdropView::new(&config, cx));

        let launch_cwd = std::env::current_dir()
            .ok()
            .filter(|p| p.as_path() != std::path::Path::new("/"))
            .unwrap_or_else(sessions::home);

        let (ui_tx, ui_rx) = smol::channel::unbounded::<UiRequest>();
        let ui_pump = cx.spawn_in(window, async move |this, cx| {
            while let Ok(request) = ui_rx.recv().await {
                if this.update_in(cx, |this, window, cx| this.serve(request, window, cx)).is_err() {
                    break;
                }
            }
        });

        let mut this = Self {
            config,
            sessions: Vec::new(),
            chats: Vec::new(),
            active: 0,
            pins: crate::pins::load(),
            finished_unseen: HashSet::new(),
            state_gen: 0,
            filter,
            backdrop,
            backdrop_ix: 0,
            expanded_groups: HashSet::new(),
            launch_cwd: launch_cwd.clone(),
            ui_tx,
            _ui_pump: ui_pump,
            _subs: vec![sub],
        };
        let bounds_sub = cx.observe_window_bounds(window, |this, window, cx| this.persist(window, cx));
        this._subs.push(bounds_sub);
        this.restore_chats(launch_cwd, window, cx);
        this.rescan(cx);
        // Dev hooks for scripted runs: open a session file, then send a prompt.
        if let Some(meta) = std::env::var_os("OMP_UI_OPEN").and_then(|p| sessions::read_head(std::path::Path::new(&p))) {
            this.open_session(meta, window, cx);
        }
        if let Ok(path) = std::env::var("OMP_UI_SCRIPT") {
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| crate::script::parse(&t)) {
                Ok(steps) => cx
                    .spawn_in(window, async move |_, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
                        crate::script::run(steps, cx).await;
                    })
                    .detach(),
                Err(error) => eprintln!("omp-ui: OMP_UI_SCRIPT {path}: {error}"),
            }
        }
        if std::env::var_os("OMP_UI_LIBRARY").is_some() {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
                let _ = this.update_in(cx, |this, window, cx| this.open_library(window, cx));
            })
            .detach();
        }
        if std::env::var_os("OMP_UI_SETTINGS").is_some() {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
                let _ = this.update_in(cx, |this, window, cx| this.open_settings(window, cx));
            })
            .detach();
        }
        if ["OMP_UI_DRAFT", "OMP_UI_ATTACH", "OMP_UI_EXPAND"].iter().any(|k| std::env::var_os(k).is_some()) {
            let draft = std::env::var("OMP_UI_DRAFT").ok();
            let attach = std::env::var_os("OMP_UI_ATTACH").map(PathBuf::from);
            let chat = this.chats[this.active].clone();
            chat.update(cx, |chat, cx| chat.preload(draft, attach, window, cx));
        }
        if let Ok(prompt) = std::env::var("OMP_UI_PROMPT") {
            let chat = this.chats[this.active].clone();
            chat.update(cx, |chat, cx| chat.send_text(prompt, omp_rpc::StreamingBehavior::Steer, cx));
        }
        if let Ok(later) = std::env::var("OMP_UI_PROMPT_LATER") {
            let secs = std::env::var("OMP_UI_LATER_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(15);
            let chat = this.chats[this.active].clone();
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(secs)).await;
                let _ = chat.update(cx, |chat, cx| chat.send_text(later, omp_rpc::StreamingBehavior::FollowUp, cx));
            })
            .detach();
        }
        this
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async { sessions::scan() }).await;
            let _ = this.update(cx, |this, cx| {
                this.sessions = found;
                cx.notify();
            });
        })
        .detach();
    }

    /// Reopens the chats that were open last time (their omp processes start only when used), or starts a
    /// fresh chat when there is nothing to reopen.
    fn restore_chats(&mut self, launch_cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let saved = crate::state::State::load();
        for path in &saved.chats {
            if let Some(meta) = sessions::read_head(path) {
                let cwd = PathBuf::from(&meta.cwd);
                let ui_tx = self.ui_tx.clone();
                let chat = cx.new(|cx| ChatView::new(cwd, Some(meta), ui_tx, window, cx));
                self.adopt(chat, window, cx);
            }
        }
        if self.chats.is_empty() {
            self.new_chat(launch_cwd, window, cx);
        } else {
            // Only the saved indexes that were reopened count; a missing file shifts the rest.
            let wanted = saved.chats.get(saved.active).and_then(|p| sessions::read_head(p)).map(|m| m.path);
            let ix = wanted.and_then(|path| self.chats.iter().position(|c| c.read(cx).session_path.as_ref() == Some(&path))).unwrap_or(self.chats.len() - 1);
            self.switch_chat(ix, window, cx);
        }
    }

    /// Remembers the window size and the open chats once things have been quiet for a moment.
    fn persist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state_gen += 1;
        let generation = self.state_gen;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(600)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.state_gen == generation {
                    this.write_state(window, cx);
                }
            });
        })
        .detach();
    }

    fn write_state(&self, window: &Window, cx: &App) {
        let mut state = crate::state::State::default();
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(b) => (b, false),
            WindowBounds::Maximized(b) => (b, true),
            // Fullscreen is a mode of the moment, not a size to come back to.
            WindowBounds::Fullscreen(b) => (b, false),
        };
        state.width = bounds.size.width.as_f32();
        state.height = bounds.size.height.as_f32();
        state.maximized = maximized;
        let mut active_path = None;
        for (i, chat) in self.chats.iter().enumerate() {
            if let Some(path) = chat.read(cx).session_path.clone() {
                if i == self.active {
                    active_path = Some(state.chats.len());
                }
                state.chats.push(path);
            }
        }
        state.active = active_path.unwrap_or(state.chats.len().saturating_sub(1));
        state.save();
    }

    fn adopt(&mut self, chat: Entity<ChatView>, window: &mut Window, cx: &mut Context<Self>) {
        let sub = cx.subscribe_in(&chat, window, |this, chat, event: &ChatEvent, window, cx| match event {
            ChatEvent::SessionChanged => {
                this.rescan(cx);
                this.persist(window, cx);
            }
            ChatEvent::DictationAnswer(yes) => this.dictation_answer(chat.clone(), *yes, window, cx),
        });
        self._subs.push(sub);
        // The sidebar's running dots follow each chat's working state; repaint only when it flips,
        // not for every streamed token.
        let mut was_working = false;
        let watch = cx.observe(&chat, move |this, chat, cx| {
            let working = chat.read(cx).streaming;
            if working != was_working {
                was_working = working;
                if !working && this.chats.get(this.active) != Some(&chat) {
                    this.finished_unseen.insert(chat.entity_id());
                }
                cx.notify();
                if working {
                    // A brand-new chat's file appears just after its first prompt; list it while it runs.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                        let _ = this.update(cx, |this, cx| this.rescan(cx));
                    })
                    .detach();
                }
            }
        });
        self._subs.push(watch);
        self.chats.push(chat);
        self.active = self.chats.len() - 1;
        self.finished_unseen.remove(&self.chats[self.active].entity_id());
        let chat = self.chats[self.active].clone();
        chat.update(cx, |chat, cx| chat.focus_input(window, cx));
        self.persist(window, cx);
        cx.notify();
    }

    fn new_chat(&mut self, cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let ui_tx = self.ui_tx.clone();
        let chat = cx.new(|cx| ChatView::new(cwd, None, ui_tx, window, cx));
        self.adopt(chat, window, cx);
    }

    fn open_session(&mut self, meta: SessionMeta, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.chats.iter().position(|c| c.read(cx).session_path.as_ref() == Some(&meta.path)) {
            self.active = ix;
            self.finished_unseen.remove(&self.chats[ix].entity_id());
            let chat = self.chats[ix].clone();
            chat.update(cx, |chat, cx| chat.focus_input(window, cx));
            self.persist(window, cx);
            cx.notify();
            return;
        }
        let cwd = PathBuf::from(&meta.cwd);
        let ui_tx = self.ui_tx.clone();
        let chat = cx.new(|cx| ChatView::new(cwd, Some(meta), ui_tx, window, cx));
        self.adopt(chat, window, cx);
    }

    /// Live width while a handle is dragged; saved once the drag is dropped.
    fn set_panel_width(&mut self, edge: PanelEdge, width: f32, cx: &mut Context<Self>) {
        match edge {
            PanelEdge::Sidebar => self.config.sidebar_width = width.clamp(200.0, 480.0),
            PanelEdge::Activity => self.config.activity_width = width.clamp(240.0, 640.0),
        }
        cx.set_global(self.config.clone());
        cx.notify();
    }

    /// Records the answer to the one-time dictation question. omp reads `stt.enabled` at launch, so a chat that
    /// is already running only picks it up if it is still empty and can be replaced.
    fn dictation_answer(&mut self, chat: Entity<ChatView>, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut config = self.config.clone();
        config.dictation_asked = true;
        config.dictation = yes;
        if let Err(error) = self.set_config(config, cx) {
            chat.update(cx, |c, cx| c.notice(error, cx));
        }
        if !yes {
            return;
        }
        let blank = chat.read(cx).is_blank();
        let Some(ix) = self.chats.iter().position(|c| *c == chat) else { return };
        if blank {
            let cwd = chat.read(cx).cwd.clone();
            let client = self.chats.remove(ix);
            let client = client.update(cx, |c, _| c.take_client());
            if let Some(client) = client {
                cx.background_executor().spawn(async move { stop_server(client) }).detach();
            }
            self.active = self.active.min(self.chats.len().saturating_sub(1));
            self.new_chat(cwd, window, cx);
            let fresh = self.chats[self.active].clone();
            fresh.update(cx, |c, cx| c.notice("Dictation is on. Press the mic to start.".into(), cx));
        } else {
            chat.update(cx, |c, cx| c.notice("Dictation is on. This chat started before that, so it works in new chats and after you reopen this one.".into(), cx));
        }
    }

    pub fn close_chat_at(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.chats.iter().find(|c| c.read(cx).session_path.as_deref() == Some(path)).cloned() {
            self.close_chat(chat, window, cx);
        }
    }

    /// Brings the `ix`th open chat to the front (ignored when there is none).
    fn switch_chat(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.chats.get(ix).cloned() else { return };
        self.active = ix;
        self.finished_unseen.remove(&chat.entity_id());
        chat.update(cx, |c, cx| c.focus_input(window, cx));
        self.persist(window, cx);
        cx.notify();
    }

    pub fn is_open(&self, path: &std::path::Path, cx: &App) -> bool {
        self.chats.iter().any(|c| c.read(cx).session_path.as_deref() == Some(path))
    }

    /// Closes a chat and stops its omp process (memory comes back); the session stays on disk. A chat that is
    /// still working asks first, since closing aborts it.
    pub fn close_chat(&mut self, chat: Entity<ChatView>, window: &mut Window, cx: &mut Context<Self>) {
        if !chat.read(cx).working() {
            self.close_chat_now(chat, window, cx);
            return;
        }
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, chat) = (this.clone(), chat.clone());
            alert
                .title("Stop this chat?")
                .description("The agent is still working. Closing the chat stops it. The conversation so far stays in your history.")
                .ok_text("Stop and close")
                .cancel_text("Keep working")
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let chat = chat.clone();
                    let _ = this.update(cx, |this, cx| this.close_chat_now(chat, window, cx));
                    true
                })
        });
    }

    fn close_chat_now(&mut self, chat: Entity<ChatView>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.chats.iter().position(|c| *c == chat) else { return };
        let cwd = chat.read(cx).cwd.clone();
        self.chats.remove(ix);
        self.finished_unseen.remove(&chat.entity_id());
        if ix < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.chats.len().saturating_sub(1));
        if let Some(client) = chat.update(cx, |c, _| c.take_client()) {
            cx.background_executor().spawn(async move { stop_server(client) }).detach();
        }
        if self.chats.is_empty() {
            self.new_chat(cwd, window, cx);
        } else {
            self.finished_unseen.remove(&self.chats[self.active].entity_id());
            let active = self.chats[self.active].clone();
            active.update(cx, |c, cx| c.focus_input(window, cx));
        }
        self.persist(window, cx);
        cx.notify();
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.pins.contains(id)
    }

    pub fn toggle_pin(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.pins.remove(&id) {
            self.pins.insert(id);
        }
        crate::pins::save(&self.pins);
        cx.notify();
    }

    /// Renames a chat through omp, opening it first when it is not open (omp owns the file).
    pub fn rename_session(&mut self, meta: SessionMeta, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_session(meta.clone(), window, cx);
        if let Some(chat) = self.chats.iter().find(|c| c.read(cx).session_path.as_ref() == Some(&meta.path)).cloned() {
            chat.update(cx, |chat, cx| chat.rename(name, cx));
        }
    }

    /// Removes a chat's session file and artifact directory. An open chat's omp process is stopped first:
    /// it rewrites the session file as it exits, which would bring a deleted chat back.
    pub fn delete_session(&mut self, meta: SessionMeta, window: &mut Window, cx: &mut Context<Self>) {
        let open_at = self.chats.iter().position(|c| c.read(cx).session_path.as_ref() == Some(&meta.path));
        let client = open_at.and_then(|ix| {
            let chat = self.chats.remove(ix);
            if self.active >= self.chats.len() {
                self.active = self.chats.len().saturating_sub(1);
            }
            chat.update(cx, |c, _| c.take_client())
        });
        if self.pins.remove(&meta.id) {
            crate::pins::save(&self.pins);
        }
        self.sessions.retain(|s| s.path != meta.path);
        if self.chats.is_empty() {
            let cwd = PathBuf::from(&meta.cwd);
            self.new_chat(if cwd.is_dir() { cwd } else { self.launch_cwd.clone() }, window, cx);
        }
        let path = meta.path.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    if let Some(client) = client {
                        stop_server(client);
                    }
                    std::fs::remove_file(&path).ok();
                    std::fs::remove_dir_all(path.with_extension("")).ok();
                })
                .await;
            let _ = this.update(cx, |this, cx| this.rescan(cx));
        })
        .detach();
        self.persist(window, cx);
        cx.notify();
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut entries = vec![
            entry("New chat", "Ctrl+N", PaletteAction::NewChat),
            entry("Switch branch", "other paths through this chat", PaletteAction::Branches),
            entry("Close this chat", "Ctrl+W, stops its omp process", PaletteAction::CloseChat),
            entry("Settings", "Ctrl+,", PaletteAction::Settings),
            entry("Connections", "accounts, MCP, skills", PaletteAction::Connections),
            entry("Usage", "rate limits for every provider and account", PaletteAction::Usage),
            entry("Find in this chat", "Ctrl+F", PaletteAction::Find),
            entry("Toggle activity panel", "todos, subagents, goal", PaletteAction::Activity),
            entry("Next backdrop", "Ctrl+B", PaletteAction::Backdrop),
        ];
        if let Some(chat) = self.chats.get(self.active) {
            entries.extend(chat.read(cx).slash_commands().into_iter().map(|(name, description)| entry(&format!("/{name}"), &description, PaletteAction::Slash(name))));
        }
        entries.extend(self.sessions.iter().map(|m| entry(&m.title, &sessions::project_label(&m.cwd), PaletteAction::Open(m.clone()))));
        let this = cx.entity();
        window.defer(cx, move |window, cx| crate::palette::open(this, entries, window, cx));
    }

    pub fn run_palette(&mut self, action: PaletteAction, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.chats.get(self.active).cloned();
        match action {
            PaletteAction::NewChat => {
                let cwd = active.map(|c| c.read(cx).cwd.clone()).unwrap_or_else(|| self.launch_cwd.clone());
                self.new_chat(cwd, window, cx);
            }
            PaletteAction::Settings => self.open_settings(window, cx),
            PaletteAction::Branches => {
                if let Some(chat) = active {
                    window.defer(cx, move |window, cx| crate::branches::open(chat, window, cx));
                }
            }
            PaletteAction::CloseChat => {
                if let Some(chat) = active {
                    self.close_chat(chat, window, cx);
                }
            }
            PaletteAction::Connections => self.open_library(window, cx),
            PaletteAction::Usage => self.open_usage(window, cx),
            PaletteAction::Backdrop => self.cycle_backdrop(cx),
            PaletteAction::Open(meta) => self.open_session(meta, window, cx),
            PaletteAction::Find => {
                if let Some(chat) = active {
                    chat.update(cx, |c, cx| c.open_search(window, cx));
                }
            }
            PaletteAction::Activity => {
                if let Some(chat) = active {
                    chat.update(cx, |c, cx| c.toggle_activity(cx));
                }
            }
            PaletteAction::Slash(name) => {
                if let Some(chat) = active {
                    chat.update(cx, |c, cx| c.set_draft(format!("/{name} "), window, cx));
                }
            }
        }
    }

    pub fn active_chat(&self) -> Option<Entity<ChatView>> {
        self.chats.get(self.active).cloned()
    }

    pub fn open_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        window.defer(cx, move |window, cx| crate::library::open(this, window, cx));
    }

    pub fn open_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.defer(cx, move |window, cx| crate::usage::open(window, cx));
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::settings::open(cx.weak_entity(), window, cx);
    }

    fn cycle_backdrop(&mut self, cx: &mut Context<Self>) {
        let ascii = |name: &str| Backdrop::Ascii { source: name.into(), opacity: 0.2, color: None, fps: 12.0, cell_px: 14.0 };
        let scene = |name: &str| Backdrop::Scene { scene: name.into(), opacity: 1.0, fps: 12.0, cell_px: 14.0 };
        let presets = [
            self.config.backdrop.clone(),
            ascii("rain"),
            ascii("waves"),
            ascii("stars"),
            ascii("plasma"),
            scene("koi"),
            scene("aurora"),
            scene("fireflies"),
            Backdrop::None,
        ];
        self.backdrop_ix = (self.backdrop_ix + 1) % presets.len();
        let next = presets[self.backdrop_ix].clone();
        self.backdrop.update(cx, |b, cx| b.preview(next, cx));
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Validates, applies live and saves `config`. The settings sheet calls this on every change.
    pub fn set_config(&mut self, config: Config, cx: &mut Context<Self>) -> Result<(), String> {
        config.validate()?;
        let saved = config.save();
        self.apply(config, cx);
        saved.map_err(|e| format!("applied, but could not save {}: {e}", Config::path().display()))
    }

    fn apply(&mut self, config: Config, cx: &mut Context<Self>) {
        cx.set_global(config.clone());
        theme::install(&config, cx);
        self.backdrop.update(cx, |b, cx| b.apply(&config, cx));
        self.backdrop_ix = 0;
        self.config = config;
        cx.refresh_windows();
        cx.notify();
    }

    fn describe(&self) -> String {
        let settings = serde_json::to_value(&self.config).unwrap_or_default();
        serde_json::to_string_pretty(&serde_json::json!({
            "settings": settings,
            "builtin_ascii_backdrops": BUILTIN_ASCII,
            "art_dir": Config::art_dir(),
            "config_file": Config::path(),
        }))
        .unwrap_or_default()
    }

    /// Handles a `ui_*` tool call from the agent.
    fn serve(&mut self, request: UiRequest, window: &mut Window, cx: &mut Context<Self>) {
        let reply = request.reply;
        let outcome: Result<String, String> = match request.op {
            Op::Screenshot => {
                // The scene being captured is the last one drawn, so let a few frames
                // pass so that changes just applied are in it.
                window.refresh();
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, _| {
                            let _ = reply.send(capture(window));
                        });
                    });
                });
                return;
            }
            Op::Get => Ok(self.describe()),
            Op::Reset => {
                let defaults = Config::default();
                // The new look is live even if saving fails.
                let saved = defaults.save();
                self.apply(defaults, cx);
                saved.map(|_| format!("Reset to defaults.\n{}", self.describe())).map_err(|e| format!("reset applied but not saved: {e}"))
            }
            Op::Set(patch) => match self.config.patched(patch) {
                Ok(next) => {
                    let saved = next.save();
                    self.apply(next, cx);
                    match saved {
                        Ok(()) => Ok(format!("Applied and saved.\n{}", self.describe())),
                        Err(e) => Err(format!("applied live, but could not save {}: {e}", Config::path().display())),
                    }
                }
                Err(message) => Err(message),
            },
        };
        let _ = reply.send(outcome.map(Reply::text));
    }

    fn sidebar(&self, p: Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let query = self.filter.read(cx).value().to_lowercase();
        let active_path = self.chats.get(self.active).and_then(|c| c.read(cx).session_path.clone());
        let unseen: HashSet<PathBuf> = self
            .chats
            .iter()
            .enumerate()
            .filter(|(i, c)| *i != self.active && self.finished_unseen.contains(&c.entity_id()))
            .filter_map(|(_, c)| c.read(cx).session_path.clone())
            .collect();
        let live: HashSet<PathBuf> = self
            .chats
            .iter()
            .filter(|c| c.read(cx).streaming)
            .filter_map(|c| c.read(cx).session_path.clone())
            .collect();

        // Group by project, newest group first (sessions are already newest first).
        let mut order: Vec<String> = Vec::new();
        // An open chat whose session file is not on disk yet (its first turn is still running) still gets a row.
        let extra: Vec<SessionMeta> = self
            .chats
            .iter()
            .filter_map(|chat| {
                let chat = chat.read(cx);
                let path = chat.session_path.clone()?;
                // A chat nobody has written in yet has no file and no row; omp names its session file early.
                if chat.is_blank() || self.sessions.iter().any(|s| s.path == path) {
                    return None;
                }
                Some(SessionMeta { id: format!("open-{}", path.display()), cwd: chat.cwd.to_string_lossy().into_owned(), title: chat.title.clone(), updated: std::time::SystemTime::now(), path })
            })
            .collect();
        let mut groups: std::collections::HashMap<String, Vec<&SessionMeta>> = Default::default();
        for meta in extra.iter().chain(self.sessions.iter()) {
            if !query.is_empty()
                && !meta.title.to_lowercase().contains(&query)
                && !sessions::project_label(&meta.cwd).to_lowercase().contains(&query)
            {
                continue;
            }
            let group = if self.pins.contains(&meta.id) { PINNED.to_owned() } else { meta.cwd.clone() };
            groups.entry(group.clone()).or_insert_with(|| {
                order.push(group);
                Vec::new()
            }).push(meta);
        }
        if let Some(at) = order.iter().position(|g| g == PINNED) {
            let pinned = order.remove(at);
            order.insert(0, pinned);
        }

        v_flex()
            .relative()
            .w(px(self.config.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(p.border)
            .bg(Hsla { a: 0.72, ..p.bg })
            .child(resize_handle("sidebar-resize", SidebarDrag, true, p.accent))
            .child(
                h_flex()
                    .w_full()
                    .h(px(44.))
                    .px_4()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.accent).child(crate::APP_NAME))
                    .child(Button::new("new-chat").ghost().xsmall().label("+ New chat").on_click(cx.listener(|this, _, window, cx| {
                        let cwd = this
                            .chats
                            .get(this.active)
                            .map(|c| c.read(cx).cwd.clone())
                            .unwrap_or_else(|| this.launch_cwd.clone());
                        this.new_chat(cwd, window, cx);
                    }))),
            )
            .child(div().px_3().pb_2().child(Input::new(&self.filter).small().cleanable(true)))
            .child(
                v_flex()
                    .id("session-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_3()
                    .gap_3()
                    .children(order.into_iter().map(|cwd| {
                        let metas = &groups[&cwd];
                        let expanded = self.expanded_groups.contains(&cwd) || !query.is_empty();
                        let pinned_group = cwd == PINNED;
                        let shown = if expanded || pinned_group { metas.len() } else { metas.len().min(GROUP_LIMIT) };
                        let more = metas.len() - shown;
                        let cwd_new = PathBuf::from(&cwd);
                        let cwd_toggle = cwd.clone();
                        v_flex()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_1()
                                    .items_center()
                                    .justify_between()
                                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(if pinned_group { "Pinned".to_owned() } else { sessions::project_label(&cwd) }))
                                    .when(!pinned_group, |d| {
                                        d.child(
                                            Button::new(SharedString::from(format!("grp-new-{cwd}")))
                                                .ghost()
                                                .xsmall()
                                                .label("+")
                                                .on_click(cx.listener(move |this, _, window, cx| this.new_chat(cwd_new.clone(), window, cx))),
                                        )
                                    }),
                            )
                            .children(metas.iter().take(shown).map(|meta| {
                                let is_active = active_path.as_ref() == Some(&meta.path);
                                let is_live = live.contains(&meta.path);
                                let is_unseen = !is_live && unseen.contains(&meta.path);
                                let m = (*meta).clone();
                                let manage = (*meta).clone();
                                let group = SharedString::from(format!("row-{}", meta.id));
                                h_flex()
                                    .group(group.clone())
                                    .w_full()
                                    .pr_1()
                                    .rounded_lg()
                                    .items_center()
                                    .when(is_active, |d| d.bg(p.surface_hi))
                                    .hover(|s| s.bg(p.surface))
                                    .child(
                                        h_flex()
                                            .id(SharedString::from(meta.id.clone()))
                                            .flex_1()
                                            .min_w_0()
                                            .px_2()
                                            .py_1p5()
                                            .gap_2()
                                            .cursor_pointer()
                                            .items_center()
                                            .when(is_live, |d| {
                                                d.child(crate::anim::pulse(div().size(px(7.)).flex_shrink_0().rounded_full().bg(p.accent), format!("live-{}", meta.id), cx))
                                            })
                                            .when(is_unseen, |d| d.child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(p.ok)))
                                            .child(div().flex_1().min_w_0().truncate().text_sm().text_color(if is_active { p.text } else { p.muted }).child(meta.title.clone()))
                                            .child(div().text_xs().text_color(p.muted).child(sessions::relative_time(meta.updated)))
                                            .on_click(cx.listener(move |this, _, window, cx| this.open_session(m.clone(), window, cx))),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("manage-{}", meta.id)))
                                            .ghost()
                                            .xsmall()
                                            .label("⋯")
                                            .invisible()
                                            .group_hover(group, |s| s.visible())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let (workspace, meta) = (cx.entity(), manage.clone());
                                                window.defer(cx, move |window, cx| crate::manage::open(workspace, meta, window, cx));
                                                let _ = this;
                                            })),
                                    )
                            }))
                            .when(more > 0, |d| {
                                d.child(
                                    Button::new(SharedString::from(format!("grp-more-{cwd_toggle}")))
                                        .ghost()
                                        .xsmall()
                                        .label(format!("Show {more} more"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.expanded_groups.insert(cwd_toggle.clone());
                                            cx.notify();
                                        })),
                                )
                            })
                    })),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(44.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("open-settings")
                                    .ghost()
                                    .small()
                                    .label("Settings")
                                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
                            )
                            .child(
                                Button::new("open-library")
                                    .ghost()
                                    .small()
                                    .label("Connections")
                                    .on_click(cx.listener(|this, _, window, cx| this.open_library(window, cx))),
                            )
                            .child(
                                Button::new("open-usage")
                                    .ghost()
                                    .small()
                                    .label("Usage")
                                    .on_click(cx.listener(|this, _, window, cx| this.open_usage(window, cx))),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let sidebar = self.sidebar(p, window, cx);
        let main = self.chats.get(self.active).cloned();
        // Closing a dialog or sheet can leave nothing focused, and then no shortcut works. Give the focus back to
        // the chat once nothing is open any more.
        if window.focused(cx).is_none() && !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
            if let Some(chat) = main.clone() {
                window.defer(cx, move |window, cx| {
                    if window.focused(cx).is_none() {
                        chat.update(cx, |c, cx| c.focus_input(window, cx));
                    }
                });
            }
        }
        div()
            .size_full()
            .relative()
            .bg(p.bg)
            .text_color(p.text)
            .on_drag_move::<SidebarDrag>(cx.listener(|this, e: &DragMoveEvent<SidebarDrag>, _, cx| {
                this.set_panel_width(PanelEdge::Sidebar, (e.event.position.x - e.bounds.origin.x).as_f32(), cx);
            }))
            .on_drag_move::<ActivityDrag>(cx.listener(|this, e: &DragMoveEvent<ActivityDrag>, _, cx| {
                this.set_panel_width(PanelEdge::Activity, (e.bounds.right() - e.event.position.x).as_f32(), cx);
            }))
            .on_drop::<SidebarDrag>(cx.listener(|this, _: &SidebarDrag, _, _| {
                this.config.save().ok();
            }))
            .on_drop::<ActivityDrag>(cx.listener(|this, _: &ActivityDrag, _, _| {
                this.config.save().ok();
            }))
            .on_action(cx.listener(|this, _: &CycleBackdrop, _, cx| this.cycle_backdrop(cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| this.open_palette(window, cx)))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| {
                let n = this.chats.len().max(1);
                this.switch_chat((this.active + 1) % n, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PrevChat, window, cx| {
                let n = this.chats.len().max(1);
                this.switch_chat((this.active + n - 1) % n, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Chat1, window, cx| this.switch_chat(0, window, cx)))
            .on_action(cx.listener(|this, _: &Chat2, window, cx| this.switch_chat(1, window, cx)))
            .on_action(cx.listener(|this, _: &Chat3, window, cx| this.switch_chat(2, window, cx)))
            .on_action(cx.listener(|this, _: &Chat4, window, cx| this.switch_chat(3, window, cx)))
            .on_action(cx.listener(|this, _: &Chat5, window, cx| this.switch_chat(4, window, cx)))
            .on_action(cx.listener(|this, _: &Chat6, window, cx| this.switch_chat(5, window, cx)))
            .on_action(cx.listener(|this, _: &Chat7, window, cx| this.switch_chat(6, window, cx)))
            .on_action(cx.listener(|this, _: &Chat8, window, cx| this.switch_chat(7, window, cx)))
            .on_action(cx.listener(|this, _: &Chat9, window, cx| this.switch_chat(8, window, cx)))
            .on_action(cx.listener(|this, _: &CloseChat, window, cx| this.run_palette(PaletteAction::CloseChat, window, cx)))
            .on_action(cx.listener(|this, _: &FindInChat, window, cx| this.run_palette(PaletteAction::Find, window, cx)))
            .on_action(cx.listener(|this, _: &NewChat, window, cx| {
                let cwd = this.chats.get(this.active).map(|c| c.read(cx).cwd.clone()).unwrap_or_else(|| this.launch_cwd.clone());
                this.new_chat(cwd, window, cx);
            }))
            .child(self.backdrop.clone())
            .child(h_flex().size_full().relative().child(sidebar).child(div().flex_1().min_w_0().h_full().children(main)))
    }
}

/// PNG of the window as last drawn, scaled down to at most 1600 px wide.
fn capture(window: &Window) -> Result<Reply, String> {
    let shot = window.render_to_image().map_err(|e| format!("screenshot failed: {e}"))?;
    let (width, height) = shot.dimensions();
    let shot = if width > 1600 {
        let h = (height as f32 * 1600.0 / width as f32).round() as u32;
        image::imageops::resize(&shot, 1600, h.max(1), image::imageops::FilterType::Triangle)
    } else {
        shot
    };
    let mut png = Vec::new();
    shot.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| format!("png encoding failed: {e}"))?;
    Ok(Reply { text: format!("Screenshot of the omp-ui window ({}x{}).", shot.width(), shot.height()), png: Some(png) })
}

/// Waits for in-flight calls to let go of the client, then shuts the omp process down and waits for it.
fn stop_server(mut client: std::sync::Arc<omp_rpc::Client>) {
    for _ in 0..50 {
        match std::sync::Arc::try_unwrap(client) {
            Ok(client) => {
                let _ = client.close();
                return;
            }
            Err(shared) => {
                client = shared;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}
