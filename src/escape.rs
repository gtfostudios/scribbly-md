//! SIMD-accelerated HTML escaping, URL safety allowlist, and Unicode smuggling defense helpers.

use std::borrow::Cow;

use crate::simd::{scan_any2, scan_any3, scan_html_escape5, scan_unsafe_href};

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// Return true if `ch` is an invisible Unicode smuggling or Bidi-spoofing control character:
/// - Unicode Tag block (`U+E0000..=U+E007F`, used for invisible prompt-injection smuggling)
/// - Unicode Bidi overrides & isolates (`U+202A..=U+202E`, `U+2066..=U+2069`)
#[cfg(test)]
#[inline]
pub fn is_dangerous_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{e0000}'..='\u{e007f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// If `bytes[i..]` begins with a UTF-8 encoded dangerous invisible code point, return its byte length
/// (`3` for Bidi overrides/isolates, `4` for Unicode Tags); otherwise `0`.
#[inline]
pub(crate) fn dangerous_invisible_utf8_len(bytes: &[u8], i: usize) -> usize {
    match bytes[i] {
        // U+202A..=U+202E -> E2 80 AA..=AE; U+2066..=U+2069 -> E2 81 A6..=A9
        0xE2 if i + 2 < bytes.len() => {
            let b1 = bytes[i + 1];
            let b2 = bytes[i + 2];
            if (b1 == 0x80 && (0xAA..=0xAE).contains(&b2))
                || (b1 == 0x81 && (0xA6..=0xA9).contains(&b2))
            {
                3
            } else {
                0
            }
        }
        // U+E0000..=U+E007F -> F3 A0 80..=81 80..=BF
        0xF3 if i + 3 < bytes.len() => {
            let b1 = bytes[i + 1];
            let b2 = bytes[i + 2];
            let b3 = bytes[i + 3];
            if b1 == 0xA0 && (b2 == 0x80 || b2 == 0x81) && (0x80..=0xBF).contains(&b3) {
                4
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// Strip dangerous invisible Unicode Tag and Bidi-override characters with a single-pass SIMD
/// lead-byte scanner (`0xE2`/`0xF3`) that skips clean ASCII and UTF-8 prose with zero allocations.
pub fn strip_dangerous_unicode(input: &str) -> Cow<'_, str> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = scan_any2(bytes, 0xE2, 0xF3, 0);
    if i >= len {
        return Cow::Borrowed(input);
    }

    let mut cleaned: Option<String> = None;
    let mut last = 0usize;
    while i < len {
        let skip = dangerous_invisible_utf8_len(bytes, i);
        if skip > 0 {
            let buf = cleaned.get_or_insert_with(|| String::with_capacity(len));
            if i > last {
                buf.push_str(&input[last..i]);
            }
            i += skip;
            last = i;
        } else {
            i += 1;
        }
        i = scan_any2(bytes, 0xE2, 0xF3, i);
    }

    match cleaned {
        Some(mut buf) => {
            if last < len {
                buf.push_str(&input[last..]);
            }
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(input),
    }
}

/// Escape `&`, `<`, `>` in HTML body text using runtime-dispatched SIMD 3-byte bulk slice copies.
///
/// Body text outside attributes does not require escaping `"` or `'`, allowing a single
/// 3-byte AVX2/SSE2/NEON/simd128 scan that skips clean prose at memory-bandwidth speed.
#[inline]
pub fn push_escaped_text(out: &mut String, input: &str) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut start = 0usize;
    while start < len {
        let idx = scan_any3(bytes, b'&', b'<', b'>', start);
        if idx >= len {
            out.push_str(&input[start..]);
            return;
        }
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
}

/// Escape `&`, `<`, `>`, `"`, `'` into HTML entities (safe for both attributes and text).
/// Uses a single-pass SIMD nibble-LUT scanner (`vpshufb`/`pshufb`/`vqtbl1q_u8`) for both
/// clean and dirty strings — zero scalar byte-by-byte fallback.
#[inline]
pub fn push_escaped(out: &mut String, input: &str) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut start = 0usize;
    while start < len {
        let idx = scan_html_escape5(bytes, start);
        if idx >= len {
            out.push_str(&input[start..]);
            return;
        }
        if idx > start {
            out.push_str(&input[start..idx]);
        }
        let esc = match bytes[idx] {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            _ => "&#039;",
        };
        out.push_str(esc);
        start = idx + 1;
    }
}

/// Write a CommonMark-safe `href`/`src` attribute value: percent-encodes unsafe bytes (spaces,
/// controls, non-ASCII, `<`, `>`, `"`, `\`) while escaping `&` as `&amp;`.
/// Clean URLs copy in a single SIMD-verified bulk `memcpy`.
#[inline]
pub fn push_escaped_href(out: &mut String, url: &str) {
    let bytes = url.as_bytes();
    let len = bytes.len();
    let mut start = 0usize;
    while start < len {
        let idx = scan_unsafe_href(bytes, start);
        if idx >= len {
            out.push_str(&url[start..]);
            return;
        }
        if idx > start {
            out.push_str(&url[start..idx]);
        }
        let b = bytes[idx];
        if b == b'&' {
            out.push_str("&amp;");
        } else if b == b'\'' {
            out.push_str("&#039;");
        } else {
            let pct = [
                b'%',
                HEX_UPPER[(b >> 4) as usize],
                HEX_UPPER[(b & 0x0f) as usize],
            ];
            if let Ok(s) = std::str::from_utf8(&pct) {
                out.push_str(s);
            }
        }
        start = idx + 1;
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
/// `.domain` suffix, case-insensitive, zero heap allocations).
/// Prevents zero-click Markdown image data exfiltration.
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
    let host = authority.split(':').next().unwrap_or("");
    if host.is_empty() {
        return false;
    }
    let host_bytes = host.as_bytes();
    allowlist.iter().any(|allowed| {
        let a = allowed.trim();
        if a.is_empty() {
            return false;
        }
        let ab = a.as_bytes();
        if let Some(suffix) = a.strip_prefix('.') {
            host.eq_ignore_ascii_case(suffix)
                || (host_bytes.len() >= ab.len()
                    && host_bytes[host_bytes.len() - ab.len()..].eq_ignore_ascii_case(ab))
        } else {
            host.eq_ignore_ascii_case(a)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dangerous_invisible_utf8_matches_char_predicate_and_borrows_clean_utf8() {
        let mut buf = [0u8; 4];
        for cp in (0x2000u32..=0x20FF).chain(0xDFF80u32..=0xE0100) {
            if let Some(ch) = char::from_u32(cp) {
                let s = ch.encode_utf8(&mut buf);
                let got = dangerous_invisible_utf8_len(s.as_bytes(), 0);
                let expected = if is_dangerous_invisible(ch) {
                    s.len()
                } else {
                    0
                };
                assert_eq!(got, expected, "mismatch for U+{cp:04X}");
            }
        }

        let clean = "Hello café — 🦀 日本語";
        assert!(matches!(strip_dangerous_unicode(clean), Cow::Borrowed(_)));
        let dirty = "Hi\u{202E}bad\u{E0041}ok";
        assert_eq!(strip_dangerous_unicode(dirty).as_ref(), "Hibadok");
    }

    #[test]
    fn push_escaped_href_and_host_allowlist_work_zero_alloc() {
        let mut out = String::new();
        push_escaped_href(&mut out, "https://example.org/a b&c'd<e>");
        assert_eq!(out, "https://example.org/a%20b&amp;c&#039;d%3Ce%3E");

        let allow = vec!["cdn.Example.COM".to_string(), ".example.org".to_string()];
        assert!(is_allowed_image_host(
            "https://CDN.example.com/a.png",
            &allow
        ));
        assert!(is_allowed_image_host(
            "https://img.EXAMPLE.ORG/b.png",
            &allow
        ));
        assert!(is_allowed_image_host("https://example.org/b.png", &allow));
        assert!(!is_allowed_image_host(
            "https://evil-example.org/b.png",
            &allow
        ));
    }
}
