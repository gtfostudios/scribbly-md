//! SIMD-accelerated HTML escaping and URL safety allowlist helpers.

use memchr::memchr3;

/// Escape `&`, `<`, `>` in HTML body text using SIMD `memchr3` bulk slice copies.
///
/// Body text outside attributes does not require escaping `"` or `'`, allowing a single
/// 3-byte NEON/AVX2 scan that skips clean prose at memory-bandwidth speed.
#[inline]
pub fn push_escaped_text(out: &mut String, input: &str) {
    let bytes = input.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = memchr3(b'&', b'<', b'>', &bytes[start..]) {
        let idx = start + rel;
        if idx > start {
            out.push_str(&input[start..idx]);
        }
        let esc = match bytes[idx] {
            b'&' => "&amp;",
            b'<' => "&lt;",
            _ => "&gt;",
        };
        out.push_str(esc);
        start = idx + 1;
    }
    if start < bytes.len() {
        out.push_str(&input[start..]);
    }
}

/// Escape `&`, `<`, `>`, `"`, `'` into HTML entities (safe for both attributes and text).
#[inline]
pub fn push_escaped(out: &mut String, input: &str) {
    let bytes = input.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let esc = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#039;",
            _ => continue,
        };
        if i > last {
            out.push_str(&input[last..i]);
        }
        out.push_str(esc);
        last = i + 1;
    }
    if last < bytes.len() {
        out.push_str(&input[last..]);
    }
}

/// Allowlist check for rendered `<a href>` / `<img src>` URLs.
/// Permits `#anchor`, root-relative `/...` (rejecting protocol-relative `//`),
/// `http://`, `https://`, and `mailto:`.
#[inline]
pub fn is_safe_url(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() {
        return false;
    }
    if u.starts_with('#') {
        return true;
    }
    if u.starts_with('/') && !u.starts_with("//") {
        return true;
    }
    let bytes = u.as_bytes();
    (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://"))
        || (bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://"))
        || (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"mailto:"))
}

#[inline]
pub fn is_external_http_url(url: &str) -> bool {
    let bytes = url.trim().as_bytes();
    (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://"))
        || (bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://"))
}

/// Check if URL matches a safe private relative forum attachment path: `/forums/attachments/<digits>`.
#[inline]
pub fn is_forum_attachment_url(url: &str) -> bool {
    let Some(rest) = url.trim().strip_prefix("/forums/attachments/") else {
        return false;
    };
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}
