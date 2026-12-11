# Vendored crates and what was changed

Everything here is a copy of a published crate with a small change, wired in through `[patch.crates-io]` in
`Cargo.toml`. Each change is also stored as a unified diff in `patches/` against the exact upstream release, so it can
be re-applied after upgrading (`patch -p0 < patches/<file>` from the new crate's directory, then fix up by hand).

| Crate | Based on | Why | Files |
| --- | --- | --- | --- |
| `gpui-pre-linux` | 0.3.16 | `Window::render_to_image` for real Wayland/X11 windows (upstream supports it only on the test platform). Used by `scripts/headless-shot.sh` and the `ui_screenshot` tool. | `src/linux/wayland/window.rs`, `src/linux/x11/window.rs` (`patches/gpui-pre-linux-*.patch`) |
| `gpui-pre-wgpu` | 0.3.16 | The renderer half of the same feature: reads back the frame. | `src/wgpu_renderer.rs` (`patches/gpui-pre-wgpu-*.patch`) |
| `gpui-component` | 0.13.0 | Hand cursor on every enabled button; upstream only did that for link and text buttons. | `src/button/button.rs` (`patches/gpui-component-*.patch`) |
| `omp-rpc` | omp's RPC client | Not a patch of a published crate: a local copy of the Rust client with a `rpc_ui` launch option (`omp --mode rpc-ui`). | `launch.rs` |

`Cargo.toml` files in the first two were normalised by `cargo package`, so they differ from upstream without a real change.

When `gpui-kit` is upgraded, check each row: drop a patch if upstream now does the same, otherwise re-apply it.
