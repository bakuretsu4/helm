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

pub fn start(cwd: PathBuf, resume: Option<PathBuf>, tools: Vec<HostTool>, tx: smol::channel::Sender<AgentMsg>) {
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
