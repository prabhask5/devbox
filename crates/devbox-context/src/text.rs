//! Small text helpers for the context files.

/// `text` on one line, at most `limit` characters, with an ellipsis when cut.
pub(crate) fn clip(text: &str, limit: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= limit {
        return line;
    }
    let mut cut: String = line.chars().take(limit.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::clip;

    #[test]
    fn clipping_keeps_one_line_within_the_limit() {
        assert_eq!(clip("  two\n  lines \t here ", 40), "two lines here");
        assert_eq!(clip("abcdef", 4), "abc…");
        assert_eq!(clip("abcd", 4), "abcd");
        assert_eq!(clip("äöüß€", 3), "äö…");
    }
}
