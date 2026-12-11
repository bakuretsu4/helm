extern crate gpui_kit as gpui;

/// What the app is called on screen. The crate, config directory and binary keep the name `omp-ui`.
pub const APP_NAME: &str = "Helm";

mod agent;
mod anim;
mod assist;
mod attach;
mod backdrop;
mod scene;
mod themes;
mod usage;
mod branches;
mod chat;
mod config;
mod diff;
mod files;
mod form;
mod git;
mod library;
mod manage;
mod palette;
mod pins;
mod ring;
mod model;
mod notify;
mod sessions;
mod state;
mod subagents;
mod script;
mod settings;
mod theme;
mod ui_tools;
mod workspace;

use gpui_kit::*;

fn main() {
    let config = config::Config::load();
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        cx.set_global(config.clone());
        theme::install(&config, cx);
        workspace::bind_keys(cx);
        workspace::bind_dismiss(cx);
        cx.activate(true);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // Size and maximised state come back from last time; a compositor places the window itself.
        let saved = state::State::load();
        let bounds = Bounds::centered(None, size(px(saved.width), px(saved.height)), cx);
        let options = WindowOptions {
            window_bounds: Some(if saved.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }),
            titlebar: Some(TitlebarOptions { title: Some(APP_NAME.into()), ..Default::default() }),
            // Matches StartupWMClass in packaging/helm.desktop, so the launcher icon is used for the window.
            app_id: Some("helm".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let config = config.clone();
            cx.new(|cx| workspace::Workspace::new(config, window, cx))
        })
        .detach_and_log_err(cx);
    });
}
