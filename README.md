<p align="center">
  <img src="docs/logo/helm-mark.svg" alt="Helm logo: a ship's wheel" width="120">
</p>

<h1 align="center">Helm</h1>

Helm (the crate and binary are still called `omp-ui`) is a native desktop UI for [omp](https://omp.sh), built on [GPUI](https://gpui.rs) (via gpui-kit).
It does not reimplement the agent: each conversation runs a real `omp --mode rpc-ui` process, so your
sessions, skills, MCP servers, settings and logins are exactly the ones you use in the terminal.
Sessions are read from `~/.omp/agent/sessions` and show up in the sidebar grouped by project.

<p align="center">
  <img src="docs/screenshots/chat-dark.png" alt="A chat with an edit diff, in the dark theme" width="49%">
  <img src="docs/screenshots/chat-light.png" alt="The same chat on the light Paper background" width="49%">
</p>
<p align="center">
  <img src="docs/screenshots/activity.png" alt="Activity panel with a todo list, a running subagent and usage" width="49%">
  <img src="docs/screenshots/settings.png" alt="Settings sheet with per-category reset" width="49%">
</p>
<p align="center">
  <img src="docs/screenshots/palette.png" alt="Command palette" width="49%">
</p>

*The screenshots use made-up projects and chats; the Activity panel is a real agent run.*

## Install

Helm needs [omp](https://omp.sh) on your PATH. Pick one:

- **From source:** `scripts/install.sh` builds the release binary and installs it as `~/.local/bin/helm` with a launcher
  entry and icon (`scripts/install.sh --uninstall` removes them; your config is left alone).
- **Tarball:** `scripts/package.sh` writes `dist/helm-<version>-x86_64.tar.gz`; unpack it anywhere and run its
  `install.sh` (same install, no Rust needed).
- **Arch / CachyOS package:** `scripts/package.sh --arch` also writes `dist/helm-<version>-1-x86_64.pkg.tar.zst`
  (built from this checkout by `packaging/arch/PKGBUILD`); install it with `sudo pacman -U`.

The window remembers its size and which chats were open (`~/.config/omp-ui/state.json`).

## Run

```sh
cargo run --release      # needs the pinned nightly in rust-toolchain.toml and `omp` on PATH
```

## Keys

| Key | Action |
| --- | --- |
| Enter | Send (steers the running turn if the agent is busy) |
| Ctrl+Enter | Send as a follow-up queued after the current turn |
| Shift+Enter | Newline |
| Ctrl+N | New chat in the current project |
| Ctrl+B | Cycle backdrops (this session only) |

### Composer

- `/` lists omp's slash commands; `@` completes project files (gitignore-aware, fuzzy). Up/Down moves,
  Tab or Enter accepts, Esc closes.
- `+` attaches a picture or file. Pictures show as thumbnails and travel with the message; other files become
  `@path` mentions. Paste a picture with Ctrl+V, or drop files onto the window.
- After each finished turn up to three suggested next messages appear above the composer; Tab takes the first.
  When a session is resumed, the suggestions and the last recap omp's terminal UI saved for it come back.
- After the chat has been idle (default 2 minutes) a one-paragraph recap is added to the transcript.

omp's RPC mode generates neither suggestions nor recaps, so omp-ui asks the `helper_model` (default: your `smol`
role) through a short headless `omp -p` run with no tools and no session file. This costs one small request per
finished turn for suggestions and one per idle recap. Turn either off in Settings.

### Activity, diffs and the queue

- Edit and write tool cards show a line-numbered diff with `+N −M` counts; click a card to expand it.
- The Activity button (top right of a chat) opens a side panel with the agent's todo list and its subagents:
  live status, what each is doing, token and tool counts, Steer (send it a message) and Cancel. It opens by
  itself the first time there is something to show.
- Messages you send while the agent is working appear in a strip above the composer. Edit puts one back in the
  composer (with its pictures), × drops it, and Send now moves a follow-up ahead.

### Rewind, fork, goals and side questions

- Hover a message: **Rewind** (user messages) continues the conversation from just before it and puts its text back
  in the composer; the old branch stays in the session file. **Fork** starts a new session holding the conversation
  up to and including that message. Both are offered only while the agent is idle.
- The Activity panel starts with the **Goal**: set an objective, then Pause, Resume or Drop it. omp-ui launches omp
  with an overlay (`~/.config/omp-ui/omp-overlay.yml`, passed with `--config`) so goals keep going between turns;
  your own config.yml is not touched.
- `/btw <question>` asks omp something on the side. The answer streams into a card in the transcript and never
  enters the conversation. Plan mode has no state over RPC, so it stays the `/plan` slash command.

### Connections, usage and approvals

- **Connections** (sidebar, next to Settings): sign in to and out of omp's providers (the browser opens; any code
  prompt appears in the chat), enable or disable MCP servers (sends omp's own `/mcp enable|disable`), and insert a
  skill command into the composer. MCP servers are listed from `mcp.json` files by name, transport and host only;
  headers, arguments and environment are never read.
- **Session stats** at the bottom of the Activity panel: cost, messages, tool calls, tokens, cache and context from omp's
  session stats.
- **Usage** (sidebar, or Ctrl+K > Usage): rate-limit use for every signed-in provider and account, from `omp usage --json`:
  a bar per window (for example Claude 5 Hour and 7 Day) with time until it resets, plans, saved limit resets, and
  accounts that need signing in again. Refresh re-reads omp's report (omp refetches from a provider when its cache is stale).
- **Tool approval** (Settings, Behaviour) sets omp's `--approval-mode` for chats started afterwards: ask for writes and
  commands, ask and remember, ask for commands only, or never ask. Prompts appear in the chat. The default keeps
  whatever omp's own config says.

### Search, palette, chat management and voice

- **Ctrl+F** finds text in the chat (Enter or Next/Prev to step; the match is outlined and older messages are
  revealed as needed). **Ctrl+K** opens a command palette: app actions, any chat by title, any slash command.
- A chat row's **⋯** (on hover) opens Chat: rename (written by omp), pin to the top of the sidebar, delete. Deleting
  stops the chat's omp process first, because omp rewrites its session file on exit.
- **Dictate** (composer) records through omp's own speech-to-text and fills the composer. It needs speech-to-text on: switch on
  Dictation in Settings (Behaviour), which sets `stt.enabled` for chats started afterwards through the same overlay as
  goals. The first use may download a speech model.
- Long chats show the newest 60 messages and load older ones on request.

### Layout and menus

- Drag the sidebar's right edge or the Activity panel's left edge to resize them; the widths are saved, and also
  have sliders in Settings (Layout).
- The model menu has a search box (it searches all of omp's models, not only the first page) and an Effort row for
  the current model. Click anywhere outside the model or `+` menu to close it.
- The app's on-screen name is the `APP_NAME` constant in `src/main.rs`.

### Closing chats, notifications and copying

- **Ctrl+W** (or ⋯ → Close chat, or the palette) closes the current chat and stops its omp process; the session stays in
  the sidebar. A chat that is still working asks first.
- If omp quits on its own, a bar above the composer offers **Restart**, which resumes the same session.
- While Helm is in the background, a desktop notification (via `notify-send`) appears when a chat finishes or needs
  an answer. Switch it off under Settings, Behaviour.
- Hover a message for **Copy**; fenced code blocks have their own Copy button.

### Keyboard

Ctrl+N new chat, Ctrl+W close chat, Ctrl+Tab / Ctrl+Shift+Tab next / previous open chat, Alt+1 to 9 jump to an open chat,
Ctrl+K commands, Ctrl+F find, Escape closes the top sheet or menu, Up in an empty composer edits your last message
(the hover button on a message is **Edit**).

### Branches

Editing an earlier message (the hover **Edit** button or Up in an empty composer) or switching back leaves the old path in
the session file. Ctrl+K, "Switch branch" lists every path through the chat with its last user message; **Switch**
continues the conversation from there (omp's `navigate_tree`). It is only offered while the agent is idle.

### Light themes

With a light background the accent, success and error colours are darkened so text in them stays readable, and the
accent button gets a dark or white label as needed. Pick "Paper" under Settings, Theme, to try it.

### Tests

`cargo test` runs the unit and view tests. `scripts/smoke.sh` runs the real window in the isolated virtual session,
drives it with synthetic clicks and keys (`OMP_UI_SCRIPT`, see `src/script.rs`) and checks the results on disk and in
screenshots. `vendor/PATCHES.md` lists the vendored crates and what was changed in each.

### Settings

The sidebar's Settings button (or Ctrl+,) opens a sheet with theme, fonts, layout, backdrop and behaviour
switches. Everything applies live and is saved to the config file. Each category has its own Reset button (greyed
out while it is at its defaults); "Reset to defaults" at the bottom resets everything.

In the sidebar, a chat that is working shows a pulsing dot.

## Appearance

`~/.config/omp-ui/config.json` (all keys optional):

```json
{
  "accent": "#a78bfa",
  "background": "#0c0c0f",
  "font": "Inter",
  "mono_font": "JetBrains Mono",
  "backdrop": { "kind": "ascii", "source": "plasma", "opacity": 0.18, "fps": 12, "cell_px": 14 }
}
```

Backdrop kinds:

- `{"kind": "none"}`
- `{"kind": "image", "path": "~/Pictures/wall.png", "opacity": 0.16}`: a picture faded into the background.
- `{"kind": "ascii", "source": "<name or file>", ...}`: `source` is a built-in animation (`plasma`, `rain`,
  `waves`, `stars`) or a text file. A file may hold several frames separated by a line containing only `---`;
  they play at `fps` (0 freezes on the first frame). `color` (`#rrggbb`) defaults to the accent.
- `{"kind": "scene", "scene": "koi", "opacity": 1, "fps": 12, "cell_px": 14}`: an animated ASCII scene drawn in
  its own colours (not tinted by the accent): `koi` (koi in a blue pond), `aurora` or `fireflies`. Settings
  > Theme > Presets applies a scene together with a matching palette.

## Let the agent restyle the app

Every chat registers four host tools with omp: `ui_get_appearance`, `ui_set_appearance`,
`ui_reset_appearance` and `ui_screenshot`. Just ask: "make it warm orange with a slow animated campfire in
the background". The agent can screenshot the window to check its own result (the image is returned to the
agent only; nothing is written to disk). Screenshots render the window's last frame offscreen, so they work
without focus and never include other windows; this needs the patched `vendor/gpui-pre-wgpu` and
`vendor/gpui-pre-linux` (upstream gpui only implements `render_to_image` on its test platform).
Changes apply live and are saved to `config.json`. Besides the settings above the agent can set `text`,
`muted`, `content_width`, `sidebar_width`, `panel_opacity`, `backdrop_fade`, `animations`, `recap`,
`recap_idle_seconds`, `suggestions`, `autocomplete` and `helper_model`. For custom ASCII art it
writes a file under `~/.config/omp-ui/art/` and points `backdrop.source` at it. Invalid values (bad colour,
missing file, unknown key) are rejected with a message so the agent can retry.

## Scripted runs

`OMP_UI_OPEN=<session.jsonl>` opens a session at startup; `OMP_UI_PROMPT='...'` sends a prompt in the
first chat; `OMP_UI_DRAFT='...'` / `OMP_UI_ATTACH=<image>` fill the composer; `OMP_UI_SETTINGS=1` opens the
settings sheet; `OMP_UI_EXPAND=1` expands every tool card; `OMP_UI_LIBRARY=1` opens Connections; `OMP_UI_SESSIONS_DIR=<dir>` lists sessions from another folder (used for the screenshots); `OMP_UI_NO_SESSION=1` keeps scripted runs out of your
session history; `OMP_UI_PROMPT_LATER` sends a second message `OMP_UI_LATER_SECS` seconds after start. `scripts/headless-shot.sh OUT.png [wait] [WxH]` runs the app in an isolated virtual KWin session
(own D-Bus, throwaway config) and saves a screenshot.

## Layout

- `src/agent.rs`: spawns and owns an omp process (blocking RPC client on its own threads).
- `src/sessions.rs`: session store reader (head-only listing, tail-only history; files can be 100+ MB).
- `src/model.rs`: transcript model shared by disk history and the live event stream.
- `src/chat.rs`, `src/chat/render.rs`: one conversation: streaming, tools, approvals, composer.
- `src/chat/composer.rs`: completion menus, attachments, paste/drop, suggestions and recap scheduling.
- `src/assist.rs`, `src/files.rs`, `src/attach.rs`, `src/anim.rs`, `src/settings.rs`: helper-model runs, project file index,
  image attachments, transitions, settings sheet.
- `src/form.rs`: renders the HTML form dialogs omp's `ask` tool sends, and builds the reply.
- `src/workspace.rs`, `src/backdrop.rs`, `src/theme.rs`, `src/config.rs`: window, sidebar, look.
- `vendor/omp-rpc`: the Rust client from the omp repo (`sdk/rust/omp-rpc`) plus an `rpc_ui` launch option.

## Logo

The logo is a ship's wheel in the app's accent gradient (`docs/logo/`): `helm-icon.svg` is the app icon on its dark tile
(also installed as the launcher icon), `helm-mark.svg` is the wheel alone on a transparent background, and
`social-preview.png` is the 1280x640 card for the repository.

## License

Helm is released under the [MIT License](LICENSE). The crates in `vendor/` keep their own licenses, which sit in each
folder: `gpui-pre-linux`, `gpui-pre-wgpu` (Zed Industries) and `gpui-component` (Longbridge) are Apache-2.0, and
`omp-rpc` is the MIT-licensed Rust client from [omp](https://github.com/can1357/oh-my-pi). `vendor/PATCHES.md` lists
what was changed in each.
