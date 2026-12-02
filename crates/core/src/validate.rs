//! Field format checks matching the OpenAPI patterns (no regex dependency).

/// `^[a-z]{2,3}$` (L1Code).
pub fn is_l1(s: &str) -> bool {
    (2..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase())
}

/// `^[A-Z]{2}$` (country code).
pub fn is_country(s: &str) -> bool {
    s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase())
}

/// `^[a-z0-9_]{1,40}$` (goal slug).
pub fn is_goal(s: &str) -> bool {
    (1..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// `us` or `uk`.
pub fn is_accent(s: &str) -> bool {
    matches!(s, "us" | "uk")
}

/// CEFR level.
pub fn is_cefr(s: &str) -> bool {
    matches!(s, "A1" | "A2" | "B1" | "B2" | "C1" | "C2")
}

/// `ItemKind`.
pub fn is_item_kind(s: &str) -> bool {
    matches!(
        s,
        "minimal_pair" | "word" | "phrase" | "sentence" | "prompt" | "perception"
    )
}

/// A pragmatic email check: one `@`, non-empty local part, a dotted domain,
/// no whitespace or control characters, at most 320 bytes.
pub fn is_email(s: &str) -> bool {
    if s.len() > 320 || s.len() < 3 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
}

/// Display name: 1 to 80 characters.
pub fn is_display_name(s: &str) -> bool {
    let n = s.chars().count();
    (1..=80).contains(&n) && !s.chars().any(char::is_control)
}

/// Accepted upload MIME types (`AudioContentType`). Parameters such as
/// `;codecs=opus` are stripped before the check; returns the bare type.
pub fn audio_content_type(s: &str) -> Option<&'static str> {
    let bare = s
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match bare.as_str() {
        "audio/webm" => Some("audio/webm"),
        "audio/ogg" => Some("audio/ogg"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some("audio/wav"),
        "audio/mp4" => Some("audio/mp4"),
        _ => None,
    }
}

/// A safe in-app redirect path: starts with one `/`, no scheme or authority,
/// no backslashes or control characters, at most 512 bytes.
pub fn is_return_path(s: &str) -> bool {
    s.starts_with('/')
        && !s.starts_with("//")
        && !s.contains('\\')
        && s.len() <= 512
        && !s.chars().any(char::is_control)
}

/// The least speech (milliseconds, after the audio crate's voice-activity detection) a
/// take of an item must contain. A single word is naturally short ("bathe" is about 0.3 s
/// with its edges trimmed), so it needs less than a phrase or sentence; clicks and bumps
/// are shorter than the detector's 60 ms floor and never count as speech at either limit.
pub fn min_speech_ms(kind: &str, text: &str) -> u32 {
    /// Words, and minimal pairs / perception items that are read as one word.
    const SINGLE_WORD_MS: u32 = 150;
    const PHRASE_MS: u32 = 300;
    let words = text
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|w| !w.is_empty())
        .count();
    if kind == "word" && words <= 1 {
        SINGLE_WORD_MS
    } else {
        PHRASE_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert!(is_l1("ja") && is_l1("yue") && !is_l1("JA") && !is_l1("j") && !is_l1("abcd"));
        assert!(is_country("JP") && !is_country("jp") && !is_country("JPN"));
        assert!(is_goal("work_meetings") && !is_goal("Work") && !is_goal(""));
        assert!(
            is_email("ann@example.com")
                && !is_email("ann")
                && !is_email("a@b")
                && !is_email("a b@c.d")
        );
        assert_eq!(
            audio_content_type("audio/webm;codecs=opus"),
            Some("audio/webm")
        );
        assert_eq!(audio_content_type("audio/mpeg"), None);
        assert!(is_return_path("/practice?x=1"));
        assert!(
            !is_return_path("//evil.example")
                && !is_return_path("https://evil.example")
                && !is_return_path("/\\evil")
        );
    }

    #[test]
    fn single_words_need_less_speech_than_phrases() {
        assert_eq!(min_speech_ms("word", "bathe"), 150);
        assert_eq!(min_speech_ms("word", " think "), 150);
        assert_eq!(min_speech_ms("phrase", "thank you"), 300);
        assert_eq!(min_speech_ms("sentence", "Please bring this."), 300);
        assert_eq!(min_speech_ms("word", "ice cream"), 300);
        assert_eq!(min_speech_ms("minimal_pair", "think / sink"), 300);
        assert_eq!(min_speech_ms("prompt", "Tell me about your day."), 300);
        assert_eq!(min_speech_ms("word", ""), 150);
    }
}
