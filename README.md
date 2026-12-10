# omp-ui

A native desktop UI for [omp](https://omp.sh), built on [GPUI](https://gpui.rs) (via gpui-kit).
It does not reimplement the agent: each conversation runs a real `omp --mode rpc-ui` process, so your
sessions, skills, MCP servers, settings and logins are exactly the ones you use in the terminal.
Sessions are read from `~/.omp/agent/sessions` and show up in the sidebar grouped by project.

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

Typing `/` in the composer lists omp's slash commands.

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

## Let the agent restyle the app

Every chat registers four host tools with omp: `ui_get_appearance`, `ui_set_appearance`,
`ui_reset_appearance` and `ui_screenshot`. Just ask: "make it warm orange with a slow animated campfire in
the background". The agent can screenshot the window to check its own result (the image is returned to the
agent only; nothing is written to disk). Screenshots render the window's last frame offscreen, so they work
without focus and never include other windows; this needs the patched `vendor/gpui-pre-wgpu` and
`vendor/gpui-pre-linux` (upstream gpui only implements `render_to_image` on its test platform).
Changes apply live and are saved to `config.json`. Besides the settings above the agent can set `text`,
`muted`, `content_width`, `sidebar_width`, `panel_opacity` and `backdrop_fade`. For custom ASCII art it
writes a file under `~/.config/omp-ui/art/` and points `backdrop.source` at it. Invalid values (bad colour,
missing file, unknown key) are rejected with a message so the agent can retry.

## Scripted runs

`OMP_UI_OPEN=<session.jsonl>` opens a session at startup; `OMP_UI_PROMPT='...'` sends a prompt in the
first chat. Intended for headless smoke tests.

## Layout

- `src/agent.rs`: spawns and owns an omp process (blocking RPC client on its own threads).
- `src/sessions.rs`: session store reader (head-only listing, tail-only history; files can be 100+ MB).
- `src/model.rs`: transcript model shared by disk history and the live event stream.
- `src/chat.rs`, `src/chat/render.rs`: one conversation: streaming, tools, approvals, composer.
- `src/form.rs`: renders the HTML form dialogs omp's `ask` tool sends, and builds the reply.
- `src/workspace.rs`, `src/backdrop.rs`, `src/theme.rs`, `src/config.rs`: window, sidebar, look.
- `vendor/omp-rpc`: the Rust client from the omp repo (`sdk/rust/omp-rpc`) plus an `rpc_ui` launch option.
