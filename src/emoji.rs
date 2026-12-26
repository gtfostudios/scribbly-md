//! Emoji shortcode lookup table.

/// Resolve an ASCII shortcode (without colons, case-insensitive) to its Unicode emoji.
#[inline]
pub fn lookup_shortcode(code: &str) -> Option<&'static str> {
    // Fast-path length guard: shortest is "cry"/"joy" (3), longest is "kissing_heart" (13).
    if code.len() < 3 || code.len() > 13 {
        return None;
    }
    let mut buf = [0u8; 13];
    for (i, &b) in code.as_bytes().iter().enumerate() {
        buf[i] = b.to_ascii_lowercase();
    }
    let lower = std::str::from_utf8(&buf[..code.len()]).ok()?;
    match lower {
        "smile" => Some("😄"),
        "smiley" => Some("😃"),
        "grinning" => Some("😀"),
        "blush" => Some("😊"),
        "wink" => Some("😉"),
        "heart_eyes" => Some("😍"),
        "kissing_heart" => Some("😘"),
        "twinkle" => Some("✨"),
        "heart" => Some("❤️"),
        "thumbsup" => Some("👍"),
        "thumbsdown" => Some("👎"),
        "ok_hand" => Some("👌"),
        "clap" => Some("👏"),
        "fire" => Some("🔥"),
        "cry" => Some("😢"),
        "sob" => Some("😭"),
        "laughing" => Some("😆"),
        "joy" => Some("😂"),
        "sweat_smile" => Some("😅"),
        "thinking" => Some("🤔"),
        "scream" => Some("😱"),
        "angry" => Some("😠"),
        "rage" => Some("😡"),
        "star" => Some("⭐"),
        "rocket" => Some("🚀"),
        "party" => Some("🎉"),
        "eyes" => Some("👀"),
        "check" => Some("✅"),
        "cross" => Some("❌"),
        "warning" => Some("⚠️"),
        _ => None,
    }
}
