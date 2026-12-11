//! Parser for the line-numbered diff text omp's `edit` tool returns in `details.diff`:
//!
//! ```text
//!  128|unchanged line
//! -130|removed line
//! +130|added line
//!
//!  190|next hunk starts after a blank line
//! ```

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Add,
    Del,
    Ctx,
    /// Separates two hunks.
    Gap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    /// Line number as printed by the tool; empty for gaps.
    pub num: String,
    pub text: String,
}

pub fn parse(diff: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in diff.lines() {
        let mut chars = line.chars();
        let kind = match chars.next() {
            Some('+') => Kind::Add,
            Some('-') => Kind::Del,
            Some(' ') => Kind::Ctx,
            None => {
                if !matches!(rows.last().map(|r: &Row| r.kind), Some(Kind::Gap) | None) {
                    rows.push(Row { kind: Kind::Gap, num: String::new(), text: String::new() });
                }
                continue;
            }
            // Not a diff row (a header or an error line): keep it visible as context.
            Some(_) => {
                rows.push(Row { kind: Kind::Ctx, num: String::new(), text: line.to_owned() });
                continue;
            }
        };
        let rest = chars.as_str();
        match rest.split_once('|') {
            Some((num, text)) if num.trim().chars().all(|c| c.is_ascii_digit()) => {
                rows.push(Row { kind, num: num.trim().to_owned(), text: text.to_owned() });
            }
            _ => rows.push(Row { kind, num: String::new(), text: rest.to_owned() }),
        }
    }
    while matches!(rows.last().map(|r| r.kind), Some(Kind::Gap)) {
        rows.pop();
    }
    rows
}

/// Added and removed line counts.
pub fn stats(rows: &[Row]) -> (usize, usize) {
    rows.iter().fold((0, 0), |(a, d), r| match r.kind {
        Kind::Add => (a + 1, d),
        Kind::Del => (a, d + 1),
        _ => (a, d),
    })
}

/// Every line of `content` as an added row, for a file the `write` tool created or replaced.
pub fn from_new_file(content: &str) -> Vec<Row> {
    content
        .lines()
        .enumerate()
        .map(|(i, text)| Row { kind: Kind::Add, num: (i + 1).to_string(), text: text.to_owned() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rows_hunks_and_counts() {
        let rows = parse(" 128|keep\n-130|old line\n+130|new line\n+131|extra\n\n 190|later\n");
        let kinds: Vec<Kind> = rows.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [Kind::Ctx, Kind::Del, Kind::Add, Kind::Add, Kind::Gap, Kind::Ctx]);
        assert_eq!(rows[1], Row { kind: Kind::Del, num: "130".into(), text: "old line".into() });
        assert_eq!(stats(&rows), (2, 1));
    }

    #[test]
    fn text_may_contain_pipes_and_stray_lines_stay_visible() {
        let rows = parse("+12|let x = a | b;\nsome header\n\n\n");
        assert_eq!(rows[0].text, "let x = a | b;");
        assert_eq!(rows[1], Row { kind: Kind::Ctx, num: String::new(), text: "some header".into() });
        assert_eq!(rows.len(), 2, "trailing gaps are dropped");
    }

    #[test]
    fn new_file_is_all_additions() {
        let rows = from_new_file("a\nb\n");
        assert_eq!(stats(&rows), (2, 0));
        assert_eq!(rows[1].num, "2");
    }
}
