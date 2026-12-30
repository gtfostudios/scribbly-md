//! Length-bucketed zero-allocation emoji shortcode lookup table.

/// Resolve an ASCII shortcode (without colons, case-insensitive) to its Unicode emoji.
#[inline]
pub fn lookup_shortcode(code: &str) -> Option<&'static str> {
    let cb = code.as_bytes();
    let len = cb.len();
    // Fast-path length guard: shortest is "cry"/"joy"/"sob" (3), longest is "kissing_heart" (13).
    if !(3..=13).contains(&len) {
        return None;
    }
    let mut buf = [0u8; 13];
    for (dst, &src) in buf.iter_mut().zip(cb.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    match len {
        3 => match &buf[..3] {
            b"cry" => Some("😢"),
            b"sob" => Some("😭"),
            b"joy" => Some("😂"),
            _ => None,
        },
        4 => match &buf[..4] {
            b"wink" => Some("😉"),
            b"clap" => Some("👏"),
            b"fire" => Some("🔥"),
            b"rage" => Some("😡"),
            b"star" => Some("⭐"),
            b"eyes" => Some("👀"),
            _ => None,
        },
        5 => match &buf[..5] {
            b"smile" => Some("😄"),
            b"blush" => Some("😊"),
            b"heart" => Some("❤️"),
            b"angry" => Some("😠"),
            b"party" => Some("🎉"),
            b"check" => Some("✅"),
            b"cross" => Some("❌"),
            _ => None,
        },
        6 => match &buf[..6] {
            b"smiley" => Some("😃"),
            b"scream" => Some("😱"),
            b"rocket" => Some("🚀"),
            _ => None,
        },
        7 => match &buf[..7] {
            b"twinkle" => Some("✨"),
            b"ok_hand" => Some("👌"),
            b"warning" => Some("⚠️"),
            _ => None,
        },
        8 => match &buf[..8] {
            b"grinning" => Some("😀"),
            b"thumbsup" => Some("👍"),
            b"laughing" => Some("😆"),
            b"thinking" => Some("🤔"),
            _ => None,
        },
        10 => match &buf[..10] {
            b"heart_eyes" => Some("😍"),
            b"thumbsdown" => Some("👎"),
            _ => None,
        },
        11 => {
            if &buf[..11] == b"sweat_smile" {
                Some("😅")
            } else {
                None
            }
        }
        13 => {
            if &buf[..13] == b"kissing_heart" {
                Some("😘")
            } else {
                None
            }
        }
        _ => None,
    }
}
