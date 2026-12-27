//! Standardized game title cleaner (inspired by `roygravy/slot`).
//!
//! Converts `"Legend of Zelda, The - Link's Awakening (USA) (Rev 1)"` into
//! `"The Legend of Zelda: Link's Awakening"`.

/// Returns a display-friendly title without region/revision tags and with leading articles restored.
pub fn clean_title(raw: &str) -> String {
    let mut s = strip_trailing_tags(raw.trim());
    // Restore trailing article before " - " or ": " or end of string.
    if let Some((head, tail)) = s.split_once(" - ") {
        let fixed_head = restore_article(head);
        s = format!("{fixed_head}: {}", tail.trim());
    } else {
        s = restore_article(&s);
    }
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        raw.trim().to_string()
    } else {
        collapsed
    }
}

fn strip_trailing_tags(input: &str) -> String {
    let mut s = input.trim().to_string();
    loop {
        let trimmed = s.trim_end();
        if let Some(rest) = strip_balanced_suffix(trimmed, '(', ')') {
            s = rest.to_string();
            continue;
        }
        if let Some(rest) = strip_balanced_suffix(trimmed, '[', ']') {
            s = rest.to_string();
            continue;
        }
        break;
    }
    s.trim().to_string()
}

fn strip_balanced_suffix(s: &str, open: char, close: char) -> Option<&str> {
    if !s.ends_with(close) {
        return None;
    }
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices().rev() {
        if ch == close {
            depth += 1;
        } else if ch == open {
            depth -= 1;
            if depth == 0 {
                return Some(s[..idx].trim_end());
            }
        }
    }
    None
}

fn restore_article(part: &str) -> String {
    let t = part.trim();
    for article in ["The", "A", "An", "La", "El", "Los", "Las", "Le", "Les"] {
        let suffix = format!(", {article}");
        if let Some(base) = t.strip_suffix(&suffix) {
            return format!("{article} {}", base.trim_end());
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_nointro_titles_and_restores_articles() {
        assert_eq!(
            clean_title("Legend of Zelda, The - The Minish Cap (USA)"),
            "The Legend of Zelda: The Minish Cap"
        );
        assert_eq!(
            clean_title("Pokemon - Emerald Version (USA, Europe) [T+Spa]"),
            "Pokemon: Emerald Version"
        );
        assert_eq!(
            clean_title("Metroid Fusion (Europe) (En,Fr,De,Es,It) (Rev 1)"),
            "Metroid Fusion"
        );
        assert_eq!(clean_title("Advance Wars"), "Advance Wars");
    }
}
