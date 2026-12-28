//! SIMD-accelerated HTML escaping, URL safety allowlist, and Unicode smuggling defense helpers.

use memchr::{memchr2, memchr3};

/// Characters allowed verbatim in CommonMark `href="..."` attributes (mirrors RFC 3986 / CommonMark).
#[rustfmt::skip]
static HREF_SAFE: [u8; 128] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 0, 1, 1, 1, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1, 1,
    0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1, 0,
];

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// Return true if `ch` is an invisible Unicode smuggling or Bidi-spoofing control character:
/// - Unicode Tag block (`U+E0000..=U+E007F`, used for invisible prompt-injection smuggling)
/// - Unicode Bidi overrides & isolates (`U+202A..=U+202E`, `U+2066..=U+2069`)
#[inline]
pub fn is_dangerous_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{e0000}'..='\u{e007f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// Strip dangerous invisible Unicode Tag and Bidi-override characters with a zero-allocation
/// ASCII fast path (skips allocation on 99.9%+ of inputs).
pub fn strip_dangerous_unicode(input: &str) -> std::borrow::Cow<'_, str> {
    if input.is_ascii() || !input.chars().any(is_dangerous_invisible) {
        return std::borrow::Cow::Borrowed(input);
    }
    let mut cleaned = String::with_capacity(input.len());
    for ch in input.chars() {
        if !is_dangerous_invisible(ch) {
            cleaned.push(ch);
        }
    }
    std::borrow::Cow::Owned(cleaned)
}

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
/// Uses a SIMD `memchr3` + `memchr2` pre-check so clean attribute values copy in one bulk `memcpy`.
#[inline]
pub fn push_escaped(out: &mut String, input: &str) {
    let bytes = input.as_bytes();
    if memchr3(b'&', b'<', b'>', bytes).is_none() && memchr2(b'"', b'\'', bytes).is_none() {
        out.push_str(input);
        return;
    }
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

/// Write a CommonMark-safe `href`/`src` attribute value: percent-encodes unsafe bytes (spaces,
/// controls, non-ASCII, `<`, `>`, `"`, `\`) while escaping `&` as `&amp;`.
pub fn push_escaped_href(out: &mut String, url: &str) {
    let bytes = url.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b < 128 && HREF_SAFE[b as usize] == 1 {
            continue;
        }
        if i > last {
            out.push_str(&url[last..i]);
        }
        if b == b'&' {
            out.push_str("&amp;");
        } else if b == b'\'' {
            out.push_str("&#039;");
        } else {
            out.push('%');
            out.push(HEX_UPPER[(b >> 4) as usize] as char);
            out.push(HEX_UPPER[(b & 0x0f) as usize] as char);
        }
        last = i + 1;
    }
    if last < bytes.len() {
        out.push_str(&url[last..]);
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

/// Check if an external `http(s)://` URL's host matches an entry in `allowlist` (exact host or
/// `.domain` suffix, case-insensitive). Prevents zero-click Markdown image data exfiltration.
pub fn is_allowed_image_host(url: &str, allowlist: &[String]) -> bool {
    if allowlist.is_empty() {
        return true;
    }
    let trimmed = url.trim();
    let rest = if trimmed.len() >= 8 && trimmed.as_bytes()[..8].eq_ignore_ascii_case(b"https://") {
        &trimmed[8..]
    } else if trimmed.len() >= 7 && trimmed.as_bytes()[..7].eq_ignore_ascii_case(b"http://") {
        &trimmed[7..]
    } else {
        // Root-relative paths (`/images/...`) are local and always permitted
        return trimmed.starts_with('/') && !trimmed.starts_with("//");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Reject userinfo (`user:pass@host`) spoofing in image URLs
    if authority.contains('@') || authority.is_empty() {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    allowlist.iter().any(|allowed| {
        let a = allowed.trim().to_ascii_lowercase();
        if a.is_empty() {
            return false;
        }
        if let Some(suffix) = a.strip_prefix('.') {
            host == suffix || host.ends_with(&a)
        } else {
            host == a
        }
    })
}

/// Check if URL is a safe root-relative local image path (`/path/...`).
/// Rejects protocol-relative `//`, `..` path segments, backslashes, and ASCII control chars.
/// When `prefixes` is non-empty, requires the trimmed URL to start with one of the prefixes.
#[inline]
pub fn is_safe_local_image_url(url: &str, prefixes: &[String]) -> bool {
    let trimmed = url.trim();
    if !trimmed.starts_with('/') || trimmed.starts_with("//") {
        return false;
    }
    if trimmed.bytes().any(|b| b == b'\\' || b < 0x20 || b == 0x7f) {
        return false;
    }
    let path_part = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    if path_part.split('/').any(|seg| seg == "..") {
        return false;
    }
    if !prefixes.is_empty() {
        return prefixes
            .iter()
            .any(|p| !p.is_empty() && trimmed.starts_with(p.as_str()));
    }
    true
}
