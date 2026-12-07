//! Name normalisation for search and sorting (00 §7.2). SQLite `LIKE`/`NOCASE` only fold ASCII,
//! so search always goes through `name_norm` computed here (Unicode-aware).

use unicode_normalization::UnicodeNormalization;

use crate::error::{ApiError, ErrorCode, Result};

/// NFC + Unicode lower-case.
pub fn name_norm(s: &str) -> String {
    s.nfc().collect::<String>().to_lowercase()
}

/// Natural sort key: lower-case, every run of digits left-padded with zeros to 8 digits.
pub fn name_sort(s: &str) -> String {
    let lower = name_norm(s);
    let mut out = String::with_capacity(lower.len() + 8);
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        if !digits.is_empty() {
            for _ in digits.chars().count()..8 {
                out.push('0');
            }
            out.push_str(digits);
            digits.clear();
        }
    };
    for c in lower.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            flush(&mut digits, &mut out);
            out.push(c);
        }
    }
    flush(&mut digits, &mut out);
    out
}

/// Escapes `%`, `_` and `\` for `LIKE ? ESCAPE '\'`.
pub fn escape_like(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 4);
    for c in q.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Library (collection) name rules (02 §11): trim, 1–60 Unicode characters, no control characters.
pub fn validate_collection_name(name: &str) -> Result<String> {
    let t = name.trim();
    let n = t.chars().count();
    if n == 0 || n > 60 || t.chars().any(char::is_control) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "invalid collection name",
        ));
    }
    Ok(t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyrillic_case_folding() {
        assert_eq!(name_norm("Привіт"), name_norm("привіт"));
        assert_eq!(name_norm("ПРИВІТ"), "привіт");
    }

    #[test]
    fn nfc_equivalence() {
        // "й" as one code point vs "и" + combining breve
        assert_eq!(name_norm("\u{439}"), name_norm("\u{438}\u{306}"));
    }

    #[test]
    fn natural_sort() {
        assert!(name_sort("Track_2") < name_sort("Track_10"));
        assert!(name_sort("track 9.mp3") < name_sort("track 10.mp3"));
        assert_eq!(name_sort("A1"), "a00000001");
        assert_eq!(name_sort("x123456789"), "x123456789"); // already longer than 8
    }

    #[test]
    fn like_escaping() {
        assert_eq!(escape_like("50%_a\\b"), "50\\%\\_a\\\\b");
    }

    #[test]
    fn collection_name_rules() {
        assert_eq!(
            validate_collection_name("  Мої пісні ").unwrap(),
            "Мої пісні"
        );
        assert!(validate_collection_name("   ").is_err());
        assert!(validate_collection_name(&"я".repeat(61)).is_err());
        assert!(validate_collection_name(&"я".repeat(60)).is_ok());
        assert!(validate_collection_name("a\nb").is_err());
    }
}
