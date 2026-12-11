//! Transcript data model, independent of the UI toolkit. Both the on-disk session
//! history and the live RPC stream are folded into these types.

use serde_json::Value;

const RESULT_CAP: usize = 8_000;

#[derive(Debug, Clone)]
pub struct ToolBlock {
    pub id: String,
    pub name: String,
    pub intent: Option<String>,
    pub args: Value,
    pub result: Option<String>,
    /// Line-numbered diff from the tool's `details.diff` (edit tools), see `crate::diff`.
    pub diff: Option<String>,
    pub is_error: bool,
    pub running: bool,
}

#[derive(Debug, Clone)]
pub enum Block {
    Text(String),
    Thinking(String),
    Tool(ToolBlock),
}

#[derive(Debug, Clone)]
pub enum Item {
    User { text: String, images: usize },
    Assistant { blocks: Vec<Block> },
    Notice { text: String, error: bool },
}

/// What one message JSON object contributes to the transcript.
pub enum Parsed {
    Item(Item),
    /// A tool result to attach to an earlier tool call.
    ToolResult { id: String, text: String, is_error: bool, diff: Option<String> },
    Skip,
}

pub fn parse_message(msg: &Value) -> Parsed {
    let role = msg.get("role").and_then(Value::as_str).unwrap_or("");
    match role {
        "user" => {
            if msg.get("synthetic").and_then(Value::as_bool) == Some(true) {
                return Parsed::Skip;
            }
            let (text, images) = flatten_user_content(msg.get("content"));
            if text.trim().is_empty() && images == 0 {
                return Parsed::Skip;
            }
            Parsed::Item(Item::User { text, images })
        }
        "assistant" => {
            let blocks = msg
                .get("content")
                .and_then(Value::as_array)
                .map(|content| content.iter().filter_map(parse_assistant_block).collect())
                .unwrap_or_default();
            Parsed::Item(Item::Assistant { blocks })
        }
        "toolResult" => Parsed::ToolResult {
            id: str_field(msg, "toolCallId"),
            text: cap(&flatten_user_content(msg.get("content")).0),
            is_error: msg.get("isError").and_then(Value::as_bool).unwrap_or(false),
            diff: diff_of(msg.get("details")),
        },
        "compactionSummary" => Parsed::Item(Item::Notice {
            text: "Earlier context was compacted".into(),
            error: false,
        }),
        "branchSummary" => Parsed::Item(Item::Notice { text: "Branch summary".into(), error: false }),
        _ => Parsed::Skip,
    }
}

fn parse_assistant_block(block: &Value) -> Option<Block> {
    match block.get("type").and_then(Value::as_str)? {
        "text" => {
            let text = str_field(block, "text");
            (!text.is_empty()).then_some(Block::Text(text))
        }
        "thinking" => {
            let text = str_field(block, "thinking");
            (!text.is_empty()).then_some(Block::Thinking(text))
        }
        "toolCall" => Some(Block::Tool(tool_from_call(block))),
        _ => None,
    }
}

/// `details.diff` of a tool result when it is a non-empty string.
pub fn diff_of(details: Option<&Value>) -> Option<String> {
    details?.get("diff")?.as_str().filter(|d| !d.trim().is_empty()).map(str::to_owned)
}

pub fn tool_from_call(call: &Value) -> ToolBlock {
    ToolBlock {
        id: str_field(call, "id"),
        name: str_field(call, "name"),
        intent: call.get("intent").and_then(Value::as_str).map(str::to_owned),
        args: call.get("arguments").cloned().unwrap_or(Value::Null),
        result: None,
        diff: None,
        is_error: false,
        running: false,
    }
}

fn flatten_user_content(content: Option<&Value>) -> (String, usize) {
    match content {
        Some(Value::String(text)) => (text.clone(), 0),
        Some(Value::Array(parts)) => {
            let mut text = String::new();
            let mut images = 0;
            for part in parts {
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(part.get("text").and_then(Value::as_str).unwrap_or(""));
                    }
                    Some("image") => images += 1,
                    _ => {}
                }
            }
            (text, images)
        }
        _ => (String::new(), 0),
    }
}

fn str_field(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

pub fn cap(text: &str) -> String {
    if text.len() <= RESULT_CAP {
        return text.to_owned();
    }
    let mut end = RESULT_CAP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… {} more bytes", &text[..end], text.len() - end)
}

/// Fold parsed messages into a transcript, attaching tool results to their calls.
pub fn push_parsed(items: &mut Vec<Item>, parsed: Parsed) {
    match parsed {
        Parsed::Item(item) => items.push(item),
        Parsed::ToolResult { id, text, is_error, diff } => {
            for item in items.iter_mut().rev() {
                if let Item::Assistant { blocks, .. } = item {
                    for block in blocks.iter_mut() {
                        if let Block::Tool(tool) = block {
                            if tool.id == id {
                                tool.result = Some(text);
                                tool.diff = diff;
                                tool.is_error = is_error;
                                tool.running = false;
                                return;
                            }
                        }
                    }
                }
            }
        }
        Parsed::Skip => {}
    }
}

/// One-line description of a tool call for the collapsed card.
pub fn tool_summary(tool: &ToolBlock) -> String {
    if let Some(intent) = tool.intent.as_deref().filter(|s| !s.is_empty()) {
        return intent.to_owned();
    }
    let args = &tool.args;
    if let Some(question) = args
        .get("questions")
        .and_then(Value::as_array)
        .and_then(|questions| questions.first())
        .and_then(|q| q.get("question"))
        .and_then(Value::as_str)
    {
        return one_line(question, 120);
    }
    for key in ["command", "path", "file", "url", "query", "pattern", "description", "task"] {
        if let Some(value) = args.get(key).and_then(Value::as_str) {
            return one_line(value, 120);
        }
    }
    if let Some(Value::Array(paths)) = args.get("paths") {
        let names: Vec<&str> = paths.iter().filter_map(Value::as_str).collect();
        return one_line(&names.join(", "), 120);
    }
    String::new()
}

pub fn one_line(text: &str, max: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let cut: String = flat.chars().take(max).collect();
        format!("{cut}…")
    }
}
