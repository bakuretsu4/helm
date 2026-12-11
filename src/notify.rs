//! Desktop notifications through the standard `notify-send` (freedesktop notifications).

/// Arguments for `notify-send`; the text is cut so a long reply does not fill the screen.
pub fn args(title: &str, body: &str) -> Vec<String> {
    let cut = |s: &str, max: usize| {
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.chars().count() > max { format!("{}…", s.chars().take(max).collect::<String>().trim_end()) } else { s }
    };
    vec!["--app-name=Helm".into(), "--icon=dialog-information".into(), "--".into(), cut(title, 80), cut(body, 160)]
}

/// Shows a notification without waiting for it; a missing `notify-send` is not an error.
pub fn send(title: &str, body: &str) {
    let args = args(title, body);
    std::thread::spawn(move || {
        let _ = std::process::Command::new("notify-send").args(args).status();
    });
}

#[cfg(test)]
mod tests {
    use super::args;

    #[test]
    fn text_is_collapsed_and_cut_and_cannot_be_read_as_an_option() {
        let a = args("--version", "line one\n\n  line two");
        assert_eq!(a[2], "--", "everything after is a plain argument");
        assert_eq!(a[3], "--version");
        assert_eq!(a[4], "line one line two");
        let long = args("t", &"word ".repeat(100));
        assert!(long[4].ends_with('…') && long[4].chars().count() <= 161);
    }
}
