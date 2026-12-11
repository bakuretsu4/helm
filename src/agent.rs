//! One `omp --mode rpc-ui` child process per open conversation. The blocking
//! `omp_rpc` client lives on its own threads; the UI sees a channel of messages.

use std::{path::PathBuf, sync::Arc, thread};

use omp_rpc::{Client, ClientOptions, Event, HostTool, LaunchOptions};

pub enum AgentMsg {
    Started(Arc<Client>),
    Event(Event),
    Failed(String),
    Closed,
}

pub fn start(cwd: PathBuf, resume: Option<PathBuf>, approval_mode: String, tools: Vec<HostTool>, tx: smol::channel::Sender<AgentMsg>) {
    thread::spawn(move || {
        let mut options = LaunchOptions {
            rpc_ui: true,
            // Scripted test runs (`OMP_UI_NO_SESSION=1`) leave no session file behind.
            no_session: std::env::var_os("OMP_UI_NO_SESSION").is_some(),
            append_system_prompt: Some(crate::ui_tools::SYSTEM_HINT.to_owned()),
            ..LaunchOptions::default()
        };
        if let Some(path) = resume {
            options.extra_args = vec!["--resume".into(), path.into_os_string()];
        }
        if !approval_mode.is_empty() {
            options.extra_args.extend(["--approval-mode".into(), approval_mode.into()]);
        }
        if let Some(overlay) = settings_overlay() {
            options.extra_args.extend(["--config".into(), overlay.into_os_string()]);
        }
        let mut process = options.process();
        process.current_dir(&cwd);
        match Client::spawn(process, ClientOptions { tools, ..ClientOptions::default() }) {
            Ok((client, events)) => {
                if tx.send_blocking(AgentMsg::Started(Arc::new(client))).is_err() {
                    return;
                }
                for event in events {
                    if tx.send_blocking(AgentMsg::Event(event)).is_err() {
                        return;
                    }
                }
                let _ = tx.send_blocking(AgentMsg::Closed);
            }
            Err(error) => {
                let _ = tx.send_blocking(AgentMsg::Failed(error.to_string()));
            }
        }
    });
}

/// Settings omp-ui needs on top of the user's own, passed with `--config` so their config.yml is untouched:
/// goals keep going between turns when driven over RPC.
fn settings_overlay() -> Option<PathBuf> {
    const OVERLAY: &str = "goal:\n  continuationModes:\n    - interactive\n    - rpc\n";
    let path = crate::config::Config::path().with_file_name("omp-overlay.yml");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(OVERLAY) {
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::write(&path, OVERLAY).ok()?;
    }
    Some(path)
}
