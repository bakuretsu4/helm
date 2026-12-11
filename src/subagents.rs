//! What the activity panel shows about each subagent, built from omp's `AgentProgress` records
//! (`subagent_progress` frames and `get_subagents` snapshots). Reading is lenient: every field is optional.

use omp_rpc::{SubagentLifecycleStatus, SubagentSnapshot, SubagentStatus};
use serde_json::{Map, Value};

use crate::model::one_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    Running,
    Completed,
    Failed,
    Aborted,
}

impl Status {
    pub fn finished(self) -> bool {
        matches!(self, Status::Completed | Status::Failed | Status::Aborted)
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => Status::Pending,
            "running" => Status::Running,
            "completed" => Status::Completed,
            "failed" => Status::Failed,
            "aborted" => Status::Aborted,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Subagent {
    pub id: String,
    pub agent: String,
    pub index: i64,
    pub status: Status,
    /// One-line description of the assignment.
    pub description: String,
    /// What it is doing right now.
    pub activity: String,
    pub tokens: u64,
    pub tools: u64,
    pub percent: Option<u64>,
    /// Newest last, at most four.
    pub recent: Vec<String>,
}

impl Subagent {
    pub fn new(id: String, agent: String, index: i64) -> Self {
        Self { id, agent, index, status: Status::Pending, description: String::new(), activity: String::new(), tokens: 0, tools: 0, percent: None, recent: Vec::new() }
    }

    pub fn from_snapshot(s: &SubagentSnapshot) -> Self {
        let mut a = Self::new(s.id.clone(), s.agent.clone(), s.index);
        a.status = match s.status {
            SubagentStatus::Pending => Status::Pending,
            SubagentStatus::Running => Status::Running,
            SubagentStatus::Completed => Status::Completed,
            SubagentStatus::Failed => Status::Failed,
            SubagentStatus::Aborted => Status::Aborted,
        };
        a.set_description(s.description.as_deref(), s.task.as_deref());
        if let Some(progress) = &s.progress {
            a.apply_progress(progress);
        }
        a
    }

    pub fn apply_lifecycle(&mut self, status: SubagentLifecycleStatus, description: Option<&str>) {
        self.status = match status {
            SubagentLifecycleStatus::Started => Status::Running,
            SubagentLifecycleStatus::Completed => Status::Completed,
            SubagentLifecycleStatus::Failed => Status::Failed,
            SubagentLifecycleStatus::Aborted => Status::Aborted,
        };
        if self.description.is_empty() {
            self.set_description(description, None);
        }
        if self.status.finished() {
            self.activity.clear();
        }
    }

    fn set_description(&mut self, description: Option<&str>, task: Option<&str>) {
        let text = description.filter(|d| !d.trim().is_empty()).or(task).unwrap_or("");
        if !text.is_empty() {
            self.description = one_line(text, 160);
        }
    }

    pub fn apply_progress(&mut self, p: &Map<String, Value>) {
        let text = |key: &str| p.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        if let Some(status) = text("status").and_then(Status::parse) {
            self.status = status;
        }
        self.set_description(text("description"), text("task"));
        self.tokens = p.get("tokens").and_then(Value::as_u64).unwrap_or(self.tokens);
        self.tools = p.get("toolCount").and_then(Value::as_u64).unwrap_or(self.tools);
        self.percent = p.get("completionPercent").and_then(Value::as_f64).map(|v| v.clamp(0.0, 100.0) as u64).or(self.percent);
        self.activity = if self.status.finished() {
            String::new()
        } else if let Some(stage) = text("stage") {
            one_line(stage, 120)
        } else if let Some(tool) = text("currentTool") {
            let detail = text("currentToolIntent").or(text("currentToolArgs")).unwrap_or("");
            one_line(&format!("{tool} {detail}"), 120)
        } else {
            text("lastIntent").map(|s| one_line(s, 120)).unwrap_or_default()
        };
        if let Some(Value::Array(recent)) = p.get("recentTools") {
            self.recent = recent
                .iter()
                .rev()
                .take(4)
                .rev()
                .filter_map(|t| {
                    let tool = t.get("tool")?.as_str()?;
                    let args = t.get("args").and_then(Value::as_str).unwrap_or("");
                    let mut line = format!("{tool} {args}");
                    let added = t.get("added").and_then(Value::as_u64).unwrap_or(0);
                    let removed = t.get("removed").and_then(Value::as_u64).unwrap_or(0);
                    if added + removed > 0 {
                        line.push_str(&format!("  +{added} −{removed}"));
                    }
                    Some(one_line(&line, 100))
                })
                .collect();
        }
    }
}

/// The entry for `id`, created (and the list re-sorted by index) when it is new.
pub fn entry<'a>(list: &'a mut Vec<Subagent>, id: &str, agent: &str, index: i64) -> &'a mut Subagent {
    let at = match list.iter().position(|a| a.id == id) {
        Some(at) => at,
        None => {
            list.push(Subagent::new(id.to_owned(), agent.to_owned(), index));
            list.sort_by(|a, b| a.index.cmp(&b.index).then_with(|| a.id.cmp(&b.id)));
            list.iter().position(|a| a.id == id).unwrap_or(0)
        }
    };
    &mut list[at]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn progress(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn progress_fills_in_activity_and_counts() {
        let mut a = Subagent::new("W1".into(), "task".into(), 0);
        a.apply_progress(&progress(json!({
            "status": "running", "task": "Implement the skill tree", "toolCount": 7, "tokens": 12345, "completionPercent": 42.0,
            "currentTool": "bash", "currentToolArgs": "cargo test", "lastIntent": "ignored while a tool runs",
            "recentTools": [
                {"tool": "read", "args": "a.rs"}, {"tool": "edit", "args": "b.rs", "added": 3, "removed": 1},
                {"tool": "grep", "args": "x"}, {"tool": "read", "args": "c.rs"}, {"tool": "bash", "args": "ls"}
            ]
        })));
        assert_eq!((a.status, a.tools, a.tokens, a.percent), (Status::Running, 7, 12345, Some(42)));
        assert_eq!(a.description, "Implement the skill tree");
        assert_eq!(a.activity, "bash cargo test");
        assert_eq!(a.recent.len(), 4);
        assert_eq!(a.recent[0], "edit b.rs +3 −1", "only the newest four are kept");
    }

    #[test]
    fn finishing_clears_activity_and_upsert_keeps_index_order() {
        let mut a = Subagent::new("A".into(), "task".into(), 1);
        a.apply_progress(&progress(json!({"status": "running", "stage": "reviewing"})));
        assert_eq!(a.activity, "reviewing");
        a.apply_lifecycle(SubagentLifecycleStatus::Completed, None);
        assert_eq!((a.status, a.activity.as_str()), (Status::Completed, ""));

        let mut list = vec![a];
        entry(&mut list, "B", "task", 0).tools = 9;
        assert_eq!(list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["B", "A"]);
        assert_eq!(entry(&mut list, "B", "task", 0).tools, 9, "an existing id is reused, not replaced");
        assert_eq!(list.len(), 2);
    }
}
