//! Chats pinned to the top of the sidebar: a list of session ids kept next to the config.

use std::{collections::BTreeSet, path::PathBuf};

pub fn path() -> PathBuf {
    crate::config::Config::path().with_file_name("pins.json")
}

pub fn parse(json: &str) -> BTreeSet<String> {
    serde_json::from_str(json).unwrap_or_default()
}

pub fn render(pins: &BTreeSet<String>) -> String {
    serde_json::to_string_pretty(pins).unwrap_or_else(|_| "[]".into())
}

pub fn load() -> BTreeSet<String> {
    std::fs::read_to_string(path()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn save(pins: &BTreeSet<String>) {
    let path = path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    std::fs::write(path, render(pins)).ok();
}

#[cfg(test)]
mod tests {
    use super::{parse, render};

    #[test]
    fn pins_round_trip_and_bad_files_mean_none() {
        let pins = ["b".to_owned(), "a".to_owned()].into_iter().collect();
        assert_eq!(parse(&render(&pins)), pins);
        assert!(parse("not json").is_empty());
        assert!(parse("{\"a\":1}").is_empty());
    }
}
