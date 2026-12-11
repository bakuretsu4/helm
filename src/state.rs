//! What Helm remembers between runs besides settings: the window size and the chats that were open.
//! Stored as `state.json` next to the config. Chats are remembered by session file; reopening one costs nothing
//! until it is used, because its omp process starts lazily.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    /// Session files of the open chats, in tab order. Chats with nothing said yet are not listed.
    pub chats: Vec<PathBuf>,
    /// Index into `chats` of the chat that was in front.
    pub active: usize,
}

impl Default for State {
    fn default() -> Self {
        Self { width: 1320.0, height: 840.0, maximized: false, chats: Vec::new(), active: 0 }
    }
}

impl State {
    pub fn path() -> PathBuf {
        crate::config::Config::path().with_file_name("state.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path()).ok().map(|t| Self::parse(&t)).unwrap_or_default()
    }

    /// A damaged or hand-edited file never stops the app: bad values fall back to defaults and sizes are
    /// kept within what a window can reasonably be.
    pub fn parse(text: &str) -> Self {
        let mut state: State = serde_json::from_str(text).unwrap_or_default();
        let d = State::default();
        if !state.width.is_finite() || !state.height.is_finite() {
            state.width = d.width;
            state.height = d.height;
        }
        state.width = state.width.clamp(640.0, 8000.0);
        state.height = state.height.clamp(480.0, 8000.0);
        state.active = state.active.min(state.chats.len().saturating_sub(1));
        state
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            // Written beside the file and renamed in, so a crash never leaves half a file.
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text + "\n").is_ok() {
                std::fs::rename(&tmp, &path).ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::State;
    use std::path::PathBuf;

    #[test]
    fn round_trips_and_survives_garbage() {
        let state = State { width: 1000.0, height: 700.0, maximized: true, chats: vec![PathBuf::from("/a.jsonl"), PathBuf::from("/b.jsonl")], active: 1 };
        assert_eq!(State::parse(&serde_json::to_string(&state).unwrap()), state);
        assert_eq!(State::parse("not json"), State::default());
        assert_eq!(State::parse("{}"), State::default());
    }

    #[test]
    fn sizes_and_the_active_index_are_kept_in_range() {
        let s = State::parse(r#"{"width": 10, "height": 99999, "chats": ["/a"], "active": 7}"#);
        assert_eq!((s.width, s.height, s.active), (640.0, 8000.0, 0));
        let s = State::parse(r#"{"width": 1e400, "chats": [], "active": 3}"#);
        assert_eq!((s.width, s.active), (State::default().width, 0));
    }
}
