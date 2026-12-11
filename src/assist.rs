//! Recaps and next-message suggestions. omp's RPC mode generates neither (the terminal UI does), so
//! this module asks a small model through a throwaway headless `omp -p` run: no session file, no
//! tools, no MCP servers, nothing added to the chat's transcript or context.

use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const SKIP: &str = "NO_PREDICTION";
const MAX_SUGGESTION_CHARS: usize = 500;
const TURN_CHARS: usize = 700;
const DIGEST_CHARS: usize = 6000;
const DIGEST_TURNS: usize = 10;
const SYSTEM: &str = "You write short plain text for a coding assistant's user interface. Follow the instructions exactly and reply with the requested text only.";

pub struct Turn {
    pub user: bool,
    pub text: String,
}

/// The last turns of the conversation as plain text, newest last, bounded in size.
pub fn digest(turns: &[Turn]) -> String {
    let mut lines: Vec<String> = turns
        .iter()
        .rev()
        .filter(|t| !t.text.trim().is_empty())
        .take(DIGEST_TURNS)
        .map(|t| format!("{}: {}", if t.user { "User" } else { "Assistant" }, clip(t.text.trim(), TURN_CHARS)))
        .collect();
    lines.reverse();
    let mut out = String::new();
    // Keep the newest turns when over budget.
    for line in lines.iter().rev() {
        if out.len() + line.len() > DIGEST_CHARS && !out.is_empty() {
            break;
        }
        out = format!("{line}\n\n{out}");
    }
    out.trim_end().to_owned()
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}…")
}

pub fn suggestions_prompt(digest: &str, count: usize) -> String {
    format!(
        "<conversation>\n{digest}\n</conversation>\n\n\
Predict the user's next message in this conversation. Reply with up to {count} different messages they might send next, one per line, most likely first, each exactly as the user would type it.\n\
- Write as the user: their voice, language, tone and typical length, judged only from the messages they typed themselves.\n\
- Follow up on the latest assistant reply: approve, redirect, ask for the next step, or report a result.\n\
- Make each line a different next step or intent, never a rewording of another line. Include only plausible ones; fewer lines is fine.\n\
- One message per line. No numbering, bullets, quotes, preamble, or markdown. Keep each short, usually under 20 words.\n\
- No confident guess: reply exactly {SKIP}"
    )
}

pub fn recap_prompt(digest: &str, task: Option<&str>) -> String {
    let task = task.map(|t| format!("\nActive task: {t}")).unwrap_or_default();
    format!(
        "<conversation>\n{digest}\n</conversation>\n\n\
The user stepped away and is returning. Write a recap in under 40 words, 1-2 plain sentences, no markdown. \
Lead with the overall goal and current task, then one next action. Skip root-cause narrative, fix internals, secondary to-dos and tangents.{task}"
    )
}

/// Up to `max` distinct one-line suggestions from a model reply; empty when it declined or rambled.
pub fn parse_suggestions(reply: &str, max: usize) -> Vec<String> {
    let lines: Vec<&str> = reply.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut out: Vec<String> = Vec::new();
    for (i, raw) in lines.iter().enumerate() {
        if out.len() == max {
            break;
        }
        let text = unquote(strip_marker(raw)).trim().to_owned();
        if text.contains(SKIP) {
            if out.is_empty() {
                return Vec::new();
            }
            continue;
        }
        if text.is_empty() || text.chars().count() > MAX_SUGGESTION_CHARS {
            continue;
        }
        // "Here are some options:" introducing the real lines below it.
        if i == 0 && lines.len() > 1 && text.ends_with(':') {
            continue;
        }
        let key: String = text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        let key = if key.is_empty() { text.clone() } else { key };
        if out.iter().any(|o| {
            let k: String = o.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
            k == key
        }) {
            continue;
        }
        out.push(text);
    }
    out
}

fn strip_marker(line: &str) -> &str {
    let l = line.trim_start();
    for marker in ["- ", "* ", "• "] {
        if let Some(rest) = l.strip_prefix(marker) {
            return rest;
        }
    }
    let digits = l.chars().take_while(char::is_ascii_digit).count();
    if (1..=2).contains(&digits) {
        let rest = &l[digits..];
        for sep in [". ", ") "] {
            if let Some(r) = rest.strip_prefix(sep) {
                return r;
            }
        }
    }
    l
}

fn unquote(text: &str) -> &str {
    let t = text.trim();
    for (open, close) in [('"', '"'), ('`', '`'), ('“', '”')] {
        if let Some(inner) = t.strip_prefix(open).and_then(|r| r.strip_suffix(close)) {
            if !inner.contains(open) {
                return inner;
            }
        }
    }
    t
}

/// A recap reply cleaned to one paragraph, or `None` when empty.
pub fn clean_recap(reply: &str) -> Option<String> {
    let flat = reply.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = flat.trim_matches(|c| c == '"' || c == '`').trim().to_owned();
    (!flat.is_empty() && flat.chars().count() <= 600).then_some(flat)
}

/// Runs one headless prompt on `model` (a model id or omp role such as `smol`) and returns stdout.
pub fn run(model: &str, prompt: &str, timeout: Duration) -> Result<String, String> {
    let mut child = Command::new("omp")
        .args(["-p", "--no-tools", "--no-session", "--no-title", "--no-context-files", "--no-skills", "--no-rules"])
        .args(["--thinking", "off", "--model", model, "--system-prompt", SYSTEM])
        .arg(prompt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start omp: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the helper model did not answer in time".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    if !status.success() {
        let detail = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("omp failed");
        return Err(detail.trim().to_owned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_are_cleaned_deduped_and_capped() {
        let reply = "Here are some options:\n1. Run the tests\n- run the tests!\n\"Commit it\"\n3) Show me the diff\n`Push it`";
        assert_eq!(parse_suggestions(reply, 3), ["Run the tests", "Commit it", "Show me the diff"]);
    }

    #[test]
    fn declined_or_rambling_replies_give_nothing() {
        assert!(parse_suggestions("NO_PREDICTION", 3).is_empty());
        assert!(parse_suggestions(&"x".repeat(501), 3).is_empty());
        assert_eq!(parse_suggestions("Ship it\nNO_PREDICTION", 3), ["Ship it"]);
    }

    #[test]
    fn digest_keeps_newest_turns_within_budget() {
        let turns: Vec<Turn> = (0..40).map(|i| Turn { user: i % 2 == 0, text: format!("message {i} {}", "x".repeat(900)) }).collect();
        let d = digest(&turns);
        assert!(d.len() <= DIGEST_CHARS + 800, "len {}", d.len());
        assert!(d.contains("message 39") && !d.contains("message 5 "));
        assert!(d.starts_with("User:") || d.starts_with("Assistant:"));
    }

    #[test]
    fn recap_is_one_trimmed_paragraph() {
        assert_eq!(clean_recap("  \"We are fixing\nthe build.\"  ").as_deref(), Some("We are fixing the build."));
        assert_eq!(clean_recap("   "), None);
    }
}
