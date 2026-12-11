//! Project file index for `@` mentions, plus the pure helpers that find the token being typed.

use std::path::Path;

const MAX_FILES: usize = 30_000;

/// Every file under `root` that gitignore rules and hidden-file rules leave visible, as
/// `/`-separated paths relative to `root`, shallowest first.
pub fn build(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let walker = ignore::WalkBuilder::new(root).follow_links(false).build();
    for entry in walker.flatten() {
        if files.len() >= MAX_FILES {
            break;
        }
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if let Ok(rel) = entry.path().strip_prefix(root) {
            files.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    files.sort_by(|a, b| a.matches('/').count().cmp(&b.matches('/').count()).then_with(|| a.cmp(b)));
    files
}

/// Best fuzzy matches of `query` among `files`, best first. An empty query lists the first files.
pub fn search<'a>(files: &'a [String], query: &str, limit: usize) -> Vec<&'a str> {
    let query = query.to_lowercase();
    if query.is_empty() {
        return files.iter().take(limit).map(String::as_str).collect();
    }
    let needle: Vec<char> = query.chars().collect();
    let mut scored: Vec<(i32, &str)> = files.iter().filter_map(|f| score(f, &needle).map(|s| (s, f.as_str()))).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())).then_with(|| a.1.cmp(b.1)));
    scored.into_iter().take(limit).map(|(_, f)| f).collect()
}

/// Fuzzy score of `needle` against a path: the better of matching inside the file name (strongly
/// preferred) and matching anywhere in the path.
fn score(path: &str, needle: &[char]) -> Option<i32> {
    let hay: Vec<char> = path.to_lowercase().chars().collect();
    let name_start = path.rfind('/').map_or(0, |i| path[..=i].chars().count());
    let in_path = greedy(&hay, needle, name_start);
    let in_name = greedy(&hay[name_start..], needle, 0).map(|s| s + 25);
    let best = in_path.into_iter().chain(in_name).max()?;
    // Prefer the whole query appearing contiguously in the file name.
    let name: String = hay[name_start..].iter().collect();
    let q: String = needle.iter().collect();
    let mut bonus = 0;
    if name.contains(&q) {
        bonus += 20;
    }
    if name.starts_with(&q) {
        bonus += 10;
    }
    Some(best + bonus - (hay.len() as i32) / 8)
}

/// Greedy subsequence match with bonuses for word starts, consecutive characters and the file name.
fn greedy(hay: &[char], needle: &[char], name_start: usize) -> Option<i32> {
    let mut score = 0;
    let mut at = 0;
    let mut prev_hit: Option<usize> = None;
    for &want in needle {
        let found = (at..hay.len()).find(|&i| hay[i] == want)?;
        score += 1;
        if prev_hit == Some(found.wrapping_sub(1)) {
            score += 6;
        }
        if found == 0 || matches!(hay[found - 1], '/' | '_' | '-' | '.' | ' ') {
            score += 4;
        }
        if found >= name_start {
            score += 3;
        }
        prev_hit = Some(found);
        at = found + 1;
    }
    Some(score)
}

/// The `@query` token that ends at `cursor` (a byte offset), as `(start, query)` where `start` is the
/// offset of the `@`. The `@` must start the text or follow whitespace.
pub fn mention_at(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = text.get(..cursor)?;
    let start = before.rfind(char::is_whitespace).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let token = &before[start..];
    token.strip_prefix('@').map(|query| (start, query))
}

/// The `/command` token when the cursor is inside the first word of a text that starts with `/`:
/// the query after the slash.
pub fn slash_at(text: &str, cursor: usize) -> Option<&str> {
    let before = text.get(..cursor)?;
    let query = before.strip_prefix('/')?;
    (!query.contains(char::is_whitespace)).then_some(query)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<String> {
        ["src/main.rs", "src/chat/render.rs", "src/chat.rs", "README.md", "docs/render-notes.md", "Cargo.toml"].map(String::from).to_vec()
    }

    #[test]
    fn fuzzy_prefers_file_name_matches() {
        let f = files();
        assert_eq!(search(&f, "render", 3)[0], "src/chat/render.rs");
        assert_eq!(search(&f, "rdm", 3)[0], "README.md");
        assert_eq!(search(&f, "cargo", 1), ["Cargo.toml"]);
        assert!(search(&f, "zzz", 5).is_empty());
        assert_eq!(search(&f, "", 2).len(), 2);
    }

    #[test]
    fn mention_token_needs_at_sign_at_word_start() {
        assert_eq!(mention_at("look at @src/ma", 15), Some((8, "src/ma")));
        assert_eq!(mention_at("@a", 2), Some((0, "a")));
        assert_eq!(mention_at("mail me@host", 12), None);
        assert_eq!(mention_at("@a b", 4), None);
        assert_eq!(mention_at("é @x", 5), Some((3, "x")));
    }

    #[test]
    fn slash_token_only_in_first_word() {
        assert_eq!(slash_at("/mo", 3), Some("mo"));
        assert_eq!(slash_at("/model gpt", 10), None);
        assert_eq!(slash_at("a /mo", 5), None);
    }
}
