//! Reads omp's own session store (`~/.omp/agent/sessions/<cwd>/*.jsonl`).
//! The files are append-only and can reach hundreds of MB, so listing reads only
//! the head of each file and history loading reads only the tail.

use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;

use crate::model::{Item, Parsed, one_line, parse_message, push_parsed};

#[derive(Debug, Clone)]
pub struct SessionMeta {
    pub path: PathBuf,
    pub id: String,
    pub cwd: String,
    pub title: String,
    pub updated: SystemTime,
}

pub fn sessions_root() -> PathBuf {
    // Lists sessions from somewhere else without touching omp's own configuration (screenshots, demos).
    if let Some(dir) = std::env::var_os("OMP_UI_SESSIONS_DIR") {
        return PathBuf::from(dir);
    }
    std::env::var_os("OMP_CODING_AGENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".omp/agent"))
        .join("sessions")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Every session on disk, newest first.
pub fn scan() -> Vec<SessionMeta> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(sessions_root()) else { return out };
    for dir in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(dir.path()) else { continue };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                if let Some(meta) = read_head(&path) {
                    out.push(meta);
                }
            }
        }
    }
    out.sort_by(|a, b| b.updated.cmp(&a.updated));
    out
}

pub fn read_head(path: &Path) -> Option<SessionMeta> {
    let file = File::open(path).ok()?;
    let updated = file.metadata().ok()?.modified().ok()?;
    let reader = BufReader::new(file);
    let mut id = String::new();
    let mut cwd = String::new();
    let mut title = String::new();
    let mut first_user = String::new();
    for line in reader.lines().take(40) {
        let Ok(line) = line else { break };
        let Ok(entry) = serde_json::from_str::<Value>(&line) else { continue };
        match entry.get("type").and_then(Value::as_str) {
            Some("session") => {
                id = entry.get("id").and_then(Value::as_str).unwrap_or("").into();
                cwd = entry.get("cwd").and_then(Value::as_str).unwrap_or("").into();
                // omp journals a rename as a `title` line ahead of the header; the header's own title is older.
                if let Some(t) = entry.get("title").and_then(Value::as_str).filter(|_| title.is_empty()) {
                    title = t.into();
                }
            }
            Some("title") | Some("title_change") => {
                if let Some(t) = entry.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                    title = t.into();
                }
            }
            Some("message") => {
                if first_user.is_empty() {
                    if let Some(msg) = entry.get("message") {
                        if let Parsed::Item(Item::User { text, .. }) = parse_message(msg) {
                            first_user = text;
                        }
                    }
                }
            }
            _ => {}
        }
        if !title.is_empty() && !id.is_empty() {
            break;
        }
        if !first_user.is_empty() && !id.is_empty() {
            break;
        }
    }
    if id.is_empty() {
        return None;
    }
    if title.is_empty() {
        title = if first_user.is_empty() { "Untitled".into() } else { one_line(&first_user, 60) };
    }
    Some(SessionMeta { path: path.to_owned(), id, cwd, title, updated })
}

fn tail_lines(path: &Path, window: u64) -> Option<(Vec<String>, bool)> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(window);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let truncated = start > 0;
    if truncated && !lines.is_empty() {
        lines.remove(0); // first line is cut mid-way
    }
    Some((lines, truncated))
}

pub struct History {
    pub items: Vec<Item>,
    /// True when the file was longer than the window that was read.
    pub truncated: bool,
    /// Raw reply of the last composer prediction omp journaled after the final message, if any.
    pub prediction: Option<String>,
}

/// Entries of the session file's tail window and the indexes of the active branch among them,
/// oldest first. The branch ends at `leaf` when given and known, else at the last entry in the file
/// (omp only journals a leaf move together with the next message).
fn read_chain(path: &Path, leaf: Option<&str>) -> Option<(Vec<Value>, Vec<usize>, bool)> {
    let (lines, truncated) = tail_lines(path, 6 * 1024 * 1024)?;
    let mut entries: Vec<Value> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for line in &lines {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        let Some(id) = entry.get("id").and_then(Value::as_str) else { continue };
        by_id.insert(id.to_owned(), entries.len());
        entries.push(entry);
    }
    // Walk from the leaf up its parent chain; reverse to chronological order.
    let mut chain = Vec::new();
    let mut cursor = leaf.and_then(|id| by_id.get(id).copied()).or(entries.len().checked_sub(1));
    while let Some(i) = cursor {
        chain.push(i);
        cursor = entries[i].get("parentId").and_then(Value::as_str).and_then(|pid| by_id.get(pid).copied());
    }
    chain.reverse();
    Some((entries, chain, truncated))
}

/// Message entry of the active branch that shows up as a user or assistant item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchEntry {
    pub id: String,
    pub parent: Option<String>,
    pub user: bool,
}

/// The user and assistant messages of the active branch, oldest first, exactly those that
/// [`load_history`] turns into transcript items.
pub fn branch_entries(path: &Path, leaf: Option<&str>) -> Vec<BranchEntry> {
    let Some((entries, chain, _)) = read_chain(path, leaf) else { return Vec::new() };
    chain
        .into_iter()
        .filter_map(|i| {
            let entry = &entries[i];
            if entry.get("type").and_then(Value::as_str) != Some("message") {
                return None;
            }
            let user = match parse_message(entry.get("message")?) {
                Parsed::Item(Item::User { .. }) => true,
                Parsed::Item(Item::Assistant { .. }) => false,
                _ => return None,
            };
            Some(BranchEntry {
                id: entry.get("id")?.as_str()?.to_owned(),
                parent: entry.get("parentId").and_then(Value::as_str).map(str::to_owned),
                user,
            })
        })
        .collect()
}

/// One end of the conversation tree: a message nothing follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub leaf: String,
    /// The last thing the user said on this path.
    pub preview: String,
    /// Messages from the start to this end.
    pub messages: usize,
    pub current: bool,
}

/// Every end of the session's message tree, newest first. `leaf` is the branch in use (as in [`load_history_at`]).
pub fn branches(path: &Path, leaf: Option<&str>) -> Vec<Branch> {
    let Some((entries, chain, _)) = read_chain(path, leaf) else { return Vec::new() };
    let by_id: HashMap<&str, usize> = entries.iter().enumerate().filter_map(|(i, e)| Some((e.get("id")?.as_str()?, i))).collect();
    let is_message = |i: usize| entries[i].get("type").and_then(Value::as_str) == Some("message");
    // The nearest message above an entry, skipping bookkeeping entries.
    let message_parent = |mut i: usize| -> Option<usize> {
        loop {
            i = *by_id.get(entries[i].get("parentId")?.as_str()?)?;
            if is_message(i) {
                return Some(i);
            }
        }
    };
    let mut has_child = vec![false; entries.len()];
    for i in (0..entries.len()).filter(|&i| is_message(i)) {
        if let Some(parent) = message_parent(i) {
            has_child[parent] = true;
        }
    }
    let current = chain.iter().rev().copied().find(|&i| is_message(i));
    let mut out = Vec::new();
    for i in (0..entries.len()).rev().filter(|&i| is_message(i) && !has_child[i]) {
        let mut preview = String::new();
        let mut messages = 0;
        let mut at = Some(i);
        while let Some(j) = at {
            messages += 1;
            if preview.is_empty() {
                if let Some(Parsed::Item(Item::User { text, .. })) = entries[j].get("message").map(parse_message) {
                    preview = one_line(&text, 80);
                }
            }
            at = message_parent(j);
        }
        let leaf = entries[i].get("id").and_then(Value::as_str).unwrap_or("").to_owned();
        out.push(Branch { leaf, preview: if preview.is_empty() { "(no message)".into() } else { preview }, messages, current: Some(i) == current });
    }
    out
}

/// What a session last used, read from its `model_change` and `thinking_level_change` entries, so a
/// resumed chat can show them before omp is running.
#[derive(Default, Debug, PartialEq)]
pub struct SavedSettings {
    /// `provider/model-id`
    pub model: Option<String>,
    pub thinking: Option<String>,
}

/// Scans the whole file (not just the transcript window): the last change may be anywhere in it.
pub fn saved_settings(path: &Path) -> SavedSettings {
    use std::io::{BufRead, BufReader};
    let mut found = SavedSettings::default();
    let Ok(file) = File::open(path) else { return found };
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    while matches!(reader.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
        if let Ok(line) = std::str::from_utf8(&buf) {
            let model = line.contains("\"type\":\"model_change\"");
            if model || line.contains("\"type\":\"thinking_level_change\"") {
                if let Ok(entry) = serde_json::from_str::<Value>(line) {
                    if model {
                        found.model = entry.get("model").and_then(Value::as_str).map(str::to_owned).or(found.model);
                    } else {
                        found.thinking = entry.get("thinkingLevel").and_then(Value::as_str).map(str::to_owned).or(found.thinking);
                    }
                }
            }
        }
        buf.clear();
    }
    found
}

/// `anthropic/claude-opus-5-5` -> `Claude Opus 5.5`: the provider and a trailing date are dropped,
/// and digit groups are joined with dots.
pub fn model_label(id: &str) -> String {
    let name = id.rsplit('/').next().unwrap_or(id);
    let mut parts: Vec<&str> = name.split('-').filter(|p| !p.is_empty()).collect();
    if parts.last().is_some_and(|p| p.len() == 8 && p.bytes().all(|b| b.is_ascii_digit())) {
        parts.pop();
    }
    let mut out = String::new();
    let mut prev_numeric = false;
    for part in parts {
        let numeric = part.bytes().all(|b| b.is_ascii_digit());
        if !out.is_empty() {
            out.push(if numeric && prev_numeric { '.' } else { ' ' });
        }
        if numeric {
            out.push_str(part);
        } else {
            let mut chars = part.chars();
            out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
            out.push_str(chars.as_str());
        }
        prev_numeric = numeric;
    }
    out
}

/// `high` -> `High`, matching how a running chat names the level.
pub fn thinking_label(level: &str) -> String {
    match level {
        "xhigh" => "XHigh".into(),
        _ => {
            let mut chars = level.chars();
            chars.next().map(|c| c.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default()
        }
    }
}

/// Active-branch transcript from the tail of the session file.
pub fn load_history(path: &Path) -> History {
    load_history_at(path, None)
}

/// Transcript of the branch ending at `leaf` (the last entry in the file when `None`).
pub fn load_history_at(path: &Path, leaf: Option<&str>) -> History {
    let Some((entries, chain, truncated)) = read_chain(path, leaf) else {
        return History { items: Vec::new(), truncated: false, prediction: None };
    };
    let mut items = Vec::new();
    let mut prediction = None;
    for i in chain {
        let entry = &entries[i];
        match entry.get("type").and_then(Value::as_str) {
            Some("message") => {
                prediction = None;
                if let Some(msg) = entry.get("message") {
                    push_parsed(&mut items, parse_message(msg));
                }
            }
            Some("model_usage") if entry.get("purpose").and_then(Value::as_str) == Some("composer-prediction") => {
                let completion = entry.get("completion");
                let offered = completion.and_then(|c| c.get("offered")).and_then(Value::as_bool) != Some(false);
                let finished = entry.get("stopReason").and_then(Value::as_str) == Some("stop");
                prediction = completion
                    .and_then(|c| c.get("reply"))
                    .and_then(Value::as_str)
                    .filter(|_| offered && finished)
                    .map(str::to_owned);
            }
            Some("compaction") => items.push(Item::Notice {
                text: "Earlier context was compacted".into(),
                error: false,
            }),
            _ => {}
        }
    }
    History { items, truncated, prediction }
}

/// The newest idle recap omp's terminal UI journaled for `session_id`, with its unix timestamp.
/// Read-only; any failure (no database, locked, no row) is "no recap".
pub fn last_recap(session_id: &str) -> Option<(String, i64)> {
    let path = std::env::var_os("OMP_CODING_AGENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".omp/agent"))
        .join("history.db");
    let db = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    db.busy_timeout(std::time::Duration::from_millis(400)).ok()?;
    db.query_row(
        "SELECT recap, created_at FROM session_recaps WHERE session_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 1",
        [session_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
    )
    .ok()
    .filter(|(recap, _)| !recap.trim().is_empty())
}

pub fn relative_time(t: SystemTime) -> String {
    let secs = SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", secs / 60),
        3600..=86399 => format!("{}h", secs / 3600),
        86400..=2591999 => format!("{}d", secs / 86400),
        _ => format!("{}mo", secs / 2592000),
    }
}

/// `/home/alyx/omp-world` -> `omp-world`; the home directory itself -> `~`.
pub fn project_label(cwd: &str) -> String {
    let home = home();
    let path = Path::new(cwd);
    if path == home {
        return "~".into();
    }
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| cwd.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Block;

    fn write_session(lines: &[&str]) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("omp-ui-test-{}-{n}.jsonl", std::process::id()));
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    #[test]
    fn history_follows_active_branch_and_attaches_tool_results() {
        let path = write_session(&[
            r#"{"type":"session","id":"s1","cwd":"/work","title":"T"}"#,
            r#"{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":[{"type":"text","text":"list files"}]}}"#,
            r#"{"type":"message","id":"b","parentId":"a","message":{"role":"assistant","content":[{"type":"toolCall","id":"t1","name":"bash","arguments":{"command":"ls"}}]}}"#,
            r#"{"type":"message","id":"c","parentId":"b","message":{"role":"toolResult","toolCallId":"t1","toolName":"bash","content":[{"type":"text","text":"a.txt"}],"isError":false}}"#,
            r#"{"type":"message","id":"d","parentId":"c","message":{"role":"assistant","content":[{"type":"text","text":"abandoned branch"}]}}"#,
            r#"{"type":"message","id":"e","parentId":"a","message":{"role":"assistant","content":[{"type":"text","text":"taken branch"}]}}"#,
        ]);
        let history = load_history(&path);
        std::fs::remove_file(&path).ok();

        assert_eq!(history.items.len(), 2, "user + the assistant on the branch that holds the last entry");
        match &history.items[1] {
            Item::Assistant { blocks, .. } => assert!(matches!(&blocks[0], Block::Text(t) if t == "taken branch")),
            other => panic!("expected assistant, got {other:?}"),
        }
    }

    #[test]
    fn branch_entries_follow_the_leaf_and_skip_tool_results() {
        let path = write_session(&[
            r#"{"type":"message","id":"u1","parentId":null,"message":{"role":"user","content":"one"}}"#,
            r#"{"type":"message","id":"a1","parentId":"u1","message":{"role":"assistant","content":[{"type":"toolCall","id":"t","name":"bash","arguments":{}}]}}"#,
            r#"{"type":"message","id":"r1","parentId":"a1","message":{"role":"toolResult","toolCallId":"t","toolName":"bash","content":[],"isError":false}}"#,
            r#"{"type":"message","id":"a2","parentId":"r1","message":{"role":"assistant","content":[{"type":"text","text":"x"}]}}"#,
            r#"{"type":"message","id":"u2","parentId":"a1","message":{"role":"user","content":"other branch"}}"#,
        ]);
        let ids = |leaf| -> Vec<String> { branch_entries(&path, leaf).into_iter().map(|e| e.id).collect() };
        assert_eq!(ids(None), ["u1", "a1", "u2"], "the last journaled entry decides the branch");
        assert_eq!(ids(Some("a2")), ["u1", "a1", "a2"], "a rewound leaf is honoured");
        assert_eq!(branch_entries(&path, Some("u1"))[0].parent, None);
        assert_eq!(branch_entries(&path, None)[2].parent.as_deref(), Some("a1"));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn branches_list_every_end_of_the_tree_and_mark_the_one_in_use() {
        let path = write_session(&[
            r#"{"type":"message","id":"u1","parentId":null,"message":{"role":"user","content":"first question"}}"#,
            r#"{"type":"message","id":"a1","parentId":"u1","message":{"role":"assistant","content":[{"type":"text","text":"answer"}]}}"#,
            r#"{"type":"model_change","id":"m1","parentId":"a1"}"#,
            r#"{"type":"message","id":"u2","parentId":"m1","message":{"role":"user","content":"original follow-up"}}"#,
            r#"{"type":"message","id":"a2","parentId":"u2","message":{"role":"assistant","content":[{"type":"text","text":"x"}]}}"#,
            r#"{"type":"message","id":"u3","parentId":"a1","message":{"role":"user","content":"edited follow-up"}}"#,
        ]);
        let found = branches(&path, None);
        assert_eq!(found.iter().map(|b| b.leaf.as_str()).collect::<Vec<_>>(), ["u3", "a2"], "newest first");
        assert_eq!(found.iter().map(|b| b.current).collect::<Vec<_>>(), [true, false], "the last entry in the file is in use");
        assert_eq!(found[0].preview, "edited follow-up");
        assert_eq!(found[1].preview, "original follow-up");
        assert_eq!((found[0].messages, found[1].messages), (3, 4), "bookkeeping entries do not count");
        let other = branches(&path, Some("a2"));
        assert_eq!(other.iter().map(|b| b.current).collect::<Vec<_>>(), [false, true]);
        assert_eq!(load_history_at(&path, Some("a2")).items.len(), 4);
        assert_eq!(load_history_at(&path, None).items.len(), 3);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn saved_settings_take_the_last_model_and_effort_anywhere_in_the_file() {
        let path = write_session(&[
            r#"{"type":"model_change","id":"m1","parentId":null,"model":"anthropic/claude-sonnet-5-5"}"#,
            r#"{"type":"thinking_level_change","id":"t1","parentId":"m1","thinkingLevel":"low","configured":null}"#,
            r#"{"type":"message","id":"u1","parentId":"t1","message":{"role":"user","content":"a model_change mention in text"}}"#,
            r#"{"type":"model_change","id":"m2","parentId":"u1","model":"anthropic/claude-opus-5-5"}"#,
            r#"{"type":"thinking_level_change","id":"t2","parentId":"m2","thinkingLevel":"high","configured":null}"#,
        ]);
        let saved = saved_settings(&path);
        assert_eq!((saved.model.as_deref(), saved.thinking.as_deref()), (Some("anthropic/claude-opus-5-5"), Some("high")));
        assert_eq!(saved_settings(&path.with_extension("missing")), SavedSettings::default());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn labels_read_like_the_names_a_running_chat_shows() {
        assert_eq!(model_label("anthropic/claude-opus-5-5"), "Claude Opus 5.5");
        assert_eq!(model_label("anthropic/claude-3-5-sonnet-20241022"), "Claude 3.5 Sonnet");
        assert_eq!(model_label("gpt-5"), "Gpt 5");
        assert_eq!(thinking_label("high"), "High");
        assert_eq!(thinking_label("xhigh"), "XHigh");
        assert_eq!(thinking_label(""), "");
    }

    #[test]
    fn a_rename_line_ahead_of_the_header_wins() {
        let path = write_session(&[
            r#"{"type":"title","v":1,"title":"Renamed","source":"user"}"#,
            r#"{"type":"session","id":"s1","cwd":"/work","title":"Original"}"#,
        ]);
        let meta = read_head(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(meta.title, "Renamed");
    }

    #[test]
    fn prediction_survives_only_when_nothing_followed_it() {
        let usage = r#"{"type":"model_usage","id":"u","parentId":"b","purpose":"composer-prediction","stopReason":"stop","completion":{"offered":true,"reply":"Run the tests\nCommit it"}}"#;
        let path = write_session(&[
            r#"{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"go"}}"#,
            r#"{"type":"message","id":"b","parentId":"a","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#,
            usage,
        ]);
        let history = load_history(&path);
        std::fs::remove_file(&path).ok();
        assert_eq!(history.prediction.as_deref(), Some("Run the tests\nCommit it"));

        let path = write_session(&[
            r#"{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"go"}}"#,
            usage.replace("\"parentId\":\"b\"", "\"parentId\":\"a\"").as_str(),
            r#"{"type":"message","id":"c","parentId":"u","message":{"role":"user","content":"next"}}"#,
        ]);
        let history = load_history(&path);
        std::fs::remove_file(&path).ok();
        assert_eq!(history.prediction, None);
    }

    #[test]
    fn tool_result_is_attached_to_its_call() {
        let path = write_session(&[
            r#"{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"go"}}"#,
            r#"{"type":"message","id":"b","parentId":"a","message":{"role":"assistant","content":[{"type":"toolCall","id":"t1","name":"bash","arguments":{"command":"ls"}}]}}"#,
            r#"{"type":"message","id":"c","parentId":"b","message":{"role":"toolResult","toolCallId":"t1","toolName":"bash","content":[{"type":"text","text":"a.txt"}],"isError":true}}"#,
        ]);
        let history = load_history(&path);
        std::fs::remove_file(&path).ok();
        let Item::Assistant { blocks, .. } = &history.items[1] else { panic!("no assistant item") };
        let Block::Tool(tool) = &blocks[0] else { panic!("no tool block") };
        assert_eq!(tool.result.as_deref(), Some("a.txt"));
        assert!(tool.is_error);
        assert!(!tool.running);
    }

    #[test]
    fn listing_uses_header_title_without_reading_whole_file() {
        let path = write_session(&[
            r#"{"type":"session","id":"s9","cwd":"/work/proj","title":"Fix the thing"}"#,
            r#"{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"hello"}}"#,
        ]);
        let meta = read_head(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!((meta.id.as_str(), meta.cwd.as_str(), meta.title.as_str()), ("s9", "/work/proj", "Fix the thing"));
    }
}
