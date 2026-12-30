//! Colours for text that a program printed without any: errors, warnings,
//! numbers, paths, addresses and quoted parts.

/// Colour of the theme for each character; None leaves it alone.
pub fn paint(s: &[char]) -> Vec<Option<u8>> {
    let mut out = vec![None; s.len()];
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < s.len() {
        if s[i].is_whitespace() || s[i] == '\0' {
            i += 1;
            continue;
        }
        // A quoted part, if it ends on the same line.
        let before = i.checked_sub(1).map(|n| s[n]);
        if matches!(s[i], '"' | '\'' | '`') && before.is_none_or(|c| !part(c)) {
            if let Some(n) = s[i + 1..].iter().position(|c| *c == s[i]).filter(|n| *n > 0) {
                out[i..i + n + 2].fill(Some(2));
                i += n + 2;
                continue;
            }
        }
        let n = s[i..].iter().position(|c| c.is_whitespace() || matches!(c, '"' | '`')).map_or(s.len(), |n| n + i).max(i + 1);
        let word: String = s[i..n].iter().collect();
        if let Some(at) = word.find("http://").or_else(|| word.find("https://")) {
            let at = i + word[..at].chars().count();
            out[at..n].fill(Some(6));
        } else if is_path(&word) {
            out[i..n].fill(Some(4));
        } else if word.starts_with('-') && word.trim_start_matches('-').starts_with(char::is_alphabetic) {
            out[i..n].fill(Some(5));
        } else {
            let mut a = i;
            while a < n {
                let b = s[a..n].iter().position(|c| !part(*c)).map_or(n, |k| k + a);
                if a == b {
                    a += 1;
                    continue;
                }
                let w: String = s[a..b].iter().collect::<String>().to_lowercase();
                let color = if w.starts_with(|c: char| c.is_ascii_digit()) { Some(11) } else { meaning(&w) };
                out[a..b].fill(color);
                a = b;
            }
        }
        i = n;
    }
    out
}

fn is_path(w: &str) -> bool {
    let w = w.trim_start_matches(['(', '[', '<', '\'']);
    let mut c = w.chars();
    let drive = c.next().is_some_and(|c| c.is_ascii_alphabetic()) && c.next() == Some(':') && matches!(c.next(), Some('\\' | '/'));
    drive || ["./", "../", "~/", "~\\", ".\\", "..\\", "\\\\"].iter().any(|p| w.starts_with(p)) || (w.starts_with('/') && w[1..].contains('/')) || w.trim_matches('\\').contains('\\')
}

fn meaning(w: &str) -> Option<u8> {
    Some(match w {
        "error" | "errors" | "err" | "fail" | "failed" | "failure" | "fatal" | "exception" | "panic" | "panicked" | "denied" | "unable" | "invalid" | "missing" | "critical" => 1,
        "warning" | "warnings" | "warn" | "deprecated" | "skipped" | "timeout" | "caution" => 3,
        "ok" | "success" | "successful" | "successfully" | "succeeded" | "passed" | "done" | "finished" | "complete" | "completed" | "ready" | "running" | "enabled" => 2,
        "info" | "note" | "hint" | "tip" | "debug" => 12,
        "true" | "false" | "null" | "none" | "yes" | "no" => 13,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_by_meaning() {
        let show = |s: &str| {
            let v: Vec<char> = s.chars().collect();
            paint(&v).iter().map(|c| c.map_or('.', |c| char::from_digit(c as u32, 16).unwrap())).collect::<String>()
        };
        assert_eq!(show("Build FAILED: 2 errors"), "......111111..b.111111");
        assert_eq!(show("see https://a.b/c now"), "....6666666666666....");
        assert_eq!(show("in C:\\a\\b.rs 'x y' it's"), "...444444444.22222.....");
        assert_eq!(show("--help and/or -5"), "555555.........b");
        assert_eq!(show("\"open"), ".....");
        assert_eq!(show(""), "");
    }
}
