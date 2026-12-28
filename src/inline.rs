//! Single-pass inline Markdown text scanner:
//! handles `||spoiler||` (including cross-event open/close tokens), `:emoji:` shortcodes,
//! verified `@mentions`, and inline bare `http(s)://` URL autolinking strictly inside text events
//! (never inside code blocks, inline code, or active `<a>` links).

use memchr::{memchr, memchr2, memchr3};

use crate::emoji::lookup_shortcode;
use crate::escape::{is_safe_url, push_escaped, push_escaped_href, push_escaped_text};
use crate::{OutputStyle, RenderOptions};

pub const SPOILER_OPEN_SEMANTIC_HTML: &str =
    "<span class=\"scribbly-spoiler\" role=\"button\" tabindex=\"0\" aria-expanded=\"false\">";
pub const SPOILER_CLOSE_SEMANTIC_HTML: &str = "</span>";
pub const SPOILER_OPEN_UTILITY_HTML: &str = "<button type=\"button\" class=\"ui-spoiler\" data-spoiler-toggle=\"true\" aria-expanded=\"false\" aria-label=\"Reveal spoiler\" data-tooltip=\"Reveal spoiler\"><span class=\"ui-spoiler-text\">";
pub const SPOILER_CLOSE_UTILITY_HTML: &str = "</span></button>";

#[inline]
pub fn spoiler_tags(style: OutputStyle) -> (&'static str, &'static str) {
    match style {
        OutputStyle::Semantic => (SPOILER_OPEN_SEMANTIC_HTML, SPOILER_CLOSE_SEMANTIC_HTML),
        OutputStyle::Utility => (SPOILER_OPEN_UTILITY_HTML, SPOILER_CLOSE_UTILITY_HTML),
    }
}

/// Render plain text with inline extensions, supporting cross-event `||...||` spoilers.
///
/// `spoiler_open` tracks whether an opening `||` was emitted in an earlier `Event::Text` within
/// the current block, and `has_later_spoiler_delim` indicates whether a matching closing `||`
/// exists in a subsequent `Event::Text` of the same block (so an unmatched `||` stays literal).
pub fn push_inline_text(
    out: &mut String,
    text: &str,
    opts: &RenderOptions,
    in_link: bool,
    spoiler_open: &mut bool,
    has_later_spoiler_delim: bool,
) {
    let bytes = text.as_bytes();

    // SIMD fast path: skip prose without active inline delimiters at NEON/AVX2 speed.
    // Every `||spoiler||` contains `|`, every `:emoji:` and `http(s)://` contains `:`,
    // every `@mention` contains `@`, and every `[[wikilink]]` contains `[`.
    let need_pipe = opts.spoilers && !in_link;
    let need_colon = opts.emoji_shortcodes || (!in_link && opts.autolink_urls);
    let need_at = !in_link && !opts.mentions.is_empty();
    let need_bracket = opts.wikilinks && !in_link;
    let needs_scan = match (need_pipe, need_colon, need_at, need_bracket) {
        (false, false, false, false) => false,
        (true, false, false, false) => memchr(b'|', bytes).is_some(),
        (false, true, false, false) => memchr(b':', bytes).is_some(),
        (false, false, true, false) => memchr(b'@', bytes).is_some(),
        (false, false, false, true) => memchr(b'[', bytes).is_some(),
        (true, true, false, false) => memchr2(b'|', b':', bytes).is_some(),
        (true, false, true, false) => memchr2(b'|', b'@', bytes).is_some(),
        (true, false, false, true) => memchr2(b'|', b'[', bytes).is_some(),
        (false, true, true, false) => memchr2(b':', b'@', bytes).is_some(),
        (false, true, false, true) => memchr2(b':', b'[', bytes).is_some(),
        (false, false, true, true) => memchr2(b'@', b'[', bytes).is_some(),
        (true, true, true, false) => memchr3(b'|', b':', b'@', bytes).is_some(),
        (true, true, false, true) => memchr3(b'|', b':', b'[', bytes).is_some(),
        (true, false, true, true) => memchr3(b'|', b'@', b'[', bytes).is_some(),
        (false, true, true, true) => memchr3(b':', b'@', b'[', bytes).is_some(),
        (true, true, true, true) => {
            memchr3(b'|', b':', b'@', bytes).is_some() || memchr(b'[', bytes).is_some()
        }
    };
    if !needs_scan {
        push_escaped_text(out, text);
        return;
    }

    scan_segment(
        out,
        text,
        opts,
        in_link,
        true,
        spoiler_open,
        has_later_spoiler_delim,
    );
}

fn scan_segment(
    out: &mut String,
    text: &str,
    opts: &RenderOptions,
    in_link: bool,
    allow_spoilers: bool,
    spoiler_open: &mut bool,
    has_later_spoiler_delim: bool,
) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut plain_start = 0usize;
    // Short-circuit guards to keep unclosed `||` or `[[` strictly O(n) against DoS payloads.
    let mut no_more_spoilers = false;
    let mut no_more_wikilinks = false;

    while i < len {
        let b = bytes[i];

        // 1. Inline spoiler delimiter: `||`
        if allow_spoilers
            && opts.spoilers
            && !in_link
            && b == b'|'
            && i + 1 < len
            && bytes[i + 1] == b'|'
        {
            let (spoiler_open_html, spoiler_close_html) = spoiler_tags(opts.output_style);
            if *spoiler_open {
                // Close a cross-event spoiler opened earlier in this block
                if i > plain_start {
                    push_escaped_text(out, &text[plain_start..i]);
                }
                out.push_str(spoiler_close_html);
                *spoiler_open = false;
                i += 2;
                plain_start = i;
                continue;
            }
            if !no_more_spoilers {
                if let Some(close_rel) = find_spoiler_close(&text[i + 2..]) {
                    // Self-contained spoiler within this single text slice: ||hidden text||
                    let inner = &text[i + 2..i + 2 + close_rel];
                    if !inner.is_empty() {
                        if i > plain_start {
                            push_escaped_text(out, &text[plain_start..i]);
                        }
                        out.push_str(spoiler_open_html);
                        let mut dummy = false;
                        scan_segment(out, inner, opts, in_link, false, &mut dummy, false);
                        out.push_str(spoiler_close_html);
                        i = i + 2 + close_rel + 2;
                        plain_start = i;
                        continue;
                    }
                } else {
                    no_more_spoilers = true;
                    if has_later_spoiler_delim {
                        // Cross-event rich spoiler (e.g. ||**bold** secret||): open here, close in later Text
                        if i > plain_start {
                            push_escaped_text(out, &text[plain_start..i]);
                        }
                        out.push_str(spoiler_open_html);
                        *spoiler_open = true;
                        i += 2;
                        plain_start = i;
                        continue;
                    }
                }
            }
        }

        // 2. Inline bare URL autolink: http://... or https://...
        if !in_link && opts.autolink_urls && (b == b'h' || b == b'H') {
            let prev_ok = i == 0 || is_url_boundary_prev(bytes[i - 1]);
            if prev_ok {
                if let Some((end_idx, clean_url)) = try_match_bare_url(text, i) {
                    if i > plain_start {
                        push_escaped_text(out, &text[plain_start..i]);
                    }
                    out.push_str("<a href=\"");
                    push_escaped_href(out, clean_url);
                    if opts.output_style == crate::OutputStyle::Semantic {
                        out.push_str("\" target=\"_blank\" rel=\"noopener noreferrer\">");
                    } else {
                        out.push_str(
                            "\" class=\"text-accent hover:underline font-medium break-words\" target=\"_blank\" rel=\"noopener noreferrer\">",
                        );
                    }
                    push_escaped_text(out, clean_url);
                    out.push_str("</a>");
                    i = end_idx;
                    plain_start = i;
                    continue;
                }
            }
        }

        // 2b. Optional [[Page]] or [[Page|Label]] wikilink
        if !in_link
            && !no_more_wikilinks
            && opts.wikilinks
            && b == b'['
            && i + 1 < len
            && bytes[i + 1] == b'['
        {
            match try_match_wikilink(text, i) {
                WikilinkMatch::Matched(end_idx, slug, label) => {
                    if i > plain_start {
                        push_escaped_text(out, &text[plain_start..i]);
                    }
                    out.push_str("<a href=\"");
                    push_escaped_href(out, &slug);
                    out.push_str("\" class=\"wikilink\">");
                    push_escaped_text(out, label);
                    out.push_str("</a>");
                    i = end_idx;
                    plain_start = i;
                    continue;
                }
                WikilinkMatch::NoClosingDelim => {
                    no_more_wikilinks = true;
                }
                WikilinkMatch::Invalid => {}
            }
        }

        // 3. Emoji shortcode: :shortcode:
        if opts.emoji_shortcodes && b == b':' && i + 4 < len {
            if let Some((end_idx, emoji_str)) = try_match_emoji(text, i) {
                if i > plain_start {
                    push_escaped(out, &text[plain_start..i]);
                }
                out.push_str(emoji_str);
                i = end_idx;
                plain_start = i;
                continue;
            }
        }

        // 4. Verified @mention: (?<![A-Za-z0-9_/])@([A-Za-z0-9_]{3,32})\b
        if b == b'@' && !in_link && !opts.mentions.is_empty() {
            let prev_ok = i == 0 || {
                let p = bytes[i - 1];
                !(p.is_ascii_alphanumeric() || p == b'_' || p == b'/')
            };
            if prev_ok {
                if let Some((end_idx, username, href)) = try_match_mention(text, i, opts) {
                    if i > plain_start {
                        push_escaped(out, &text[plain_start..i]);
                    }
                    out.push_str("<a href=\"");
                    push_escaped(out, href);
                    out.push_str(
                        "\" class=\"!font-bold !no-underline text-text-primary hover:text-accent hover:!underline transition-colors\" data-mention-user=\"",
                    );
                    push_escaped(out, username);
                    out.push_str("\">@");
                    push_escaped(out, username);
                    out.push_str("</a>");
                    i = end_idx;
                    plain_start = i;
                    continue;
                }
            }
        }

        i += 1;
    }

    if plain_start < len {
        push_escaped_text(out, &text[plain_start..]);
    }
}

enum WikilinkMatch<'a> {
    Matched(usize, String, &'a str),
    NoClosingDelim,
    Invalid,
}

/// Match `[[Target]]` or `[[Target|Display Label]]` into `(end_idx, href_slug, label)`.
fn try_match_wikilink(text: &str, start: usize) -> WikilinkMatch<'_> {
    let rest = &text[start + 2..];
    let Some(close_rel) = rest.find("]]") else {
        return WikilinkMatch::NoClosingDelim;
    };
    let inner = rest[..close_rel].trim();
    if inner.is_empty() || inner.contains('\n') || inner.contains('[') {
        return WikilinkMatch::Invalid;
    }
    let (target, label) = match inner.split_once('|') {
        Some((t, l)) => (t.trim(), l.trim()),
        None => (inner, inner),
    };
    if target.is_empty() || label.is_empty() {
        return WikilinkMatch::Invalid;
    }
    let slug: String = target
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let clean_slug = slug.trim_matches('-').to_string();
    if clean_slug.is_empty() {
        return WikilinkMatch::Invalid;
    }
    WikilinkMatch::Matched(start + 2 + close_rel + 2, clean_slug, label)
}

#[inline]
fn is_url_boundary_prev(b: u8) -> bool {
    matches!(
        b,
        b' ' | b'\t' | b'\n' | b'\r' | b'(' | b'[' | b'{' | b'"' | b'\'' | b',' | b';'
    )
}

/// Match an inline `http://...` or `https://...` URL, trimming trailing sentence punctuation
/// and unbalanced closing brackets/parens.
fn try_match_bare_url(text: &str, start: usize) -> Option<(usize, &str)> {
    let rest = &text[start..];
    let rb = rest.as_bytes();
    let scheme_len = if rb.len() >= 8 && rb[..8].eq_ignore_ascii_case(b"https://") {
        8
    } else if rb.len() >= 7 && rb[..7].eq_ignore_ascii_case(b"http://") {
        7
    } else {
        return None;
    };

    let mut end = scheme_len;
    while end < rb.len() {
        let c = rb[end];
        if c.is_ascii_whitespace() || matches!(c, b'<' | b'>' | b'"' | b'\'' | b'`') {
            break;
        }
        end += 1;
    }

    let mut slice = &rest[..end];
    // Trim trailing punctuation and unbalanced `)` / `]`
    while !slice.is_empty() {
        let last = slice.as_bytes()[slice.len() - 1];
        if matches!(last, b'.' | b',' | b';' | b':' | b'!' | b'?') {
            slice = &slice[..slice.len() - 1];
        } else if last == b')' {
            let opens = slice.bytes().filter(|&x| x == b'(').count();
            let closes = slice.bytes().filter(|&x| x == b')').count();
            if closes > opens {
                slice = &slice[..slice.len() - 1];
            } else {
                break;
            }
        } else if last == b']' {
            let opens = slice.bytes().filter(|&x| x == b'[').count();
            let closes = slice.bytes().filter(|&x| x == b']').count();
            if closes > opens {
                slice = &slice[..slice.len() - 1];
            } else {
                break;
            }
        } else {
            break;
        }
    }

    // Must have a real host after scheme (at least 1 dot or localhost)
    if slice.len() <= scheme_len + 2 {
        return None;
    }
    let host_part = slice[scheme_len..]
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if !host_part.contains('.') && !host_part.starts_with("localhost") {
        return None;
    }
    if !is_safe_url(slice) {
        return None;
    }

    Some((start + slice.len(), slice))
}

/// Find closing `||` on the same line (disallowing `|` and `\n` inside).
fn find_spoiler_close(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut j = 0usize;
    while j + 1 < bytes.len() {
        let b = bytes[j];
        if b == b'\n' {
            return None;
        }
        if b == b'|' {
            if bytes[j + 1] == b'|' {
                return if j > 0 { Some(j) } else { None };
            }
            return None;
        }
        j += 1;
    }
    None
}

/// Match `:shortcode:` starting at `start` (where `bytes[start] == b':'`).
fn try_match_emoji(text: &str, start: usize) -> Option<(usize, &'static str)> {
    let bytes = text.as_bytes();
    let max_end = (start + 1 + 14).min(bytes.len());
    let mut j = start + 1;
    while j < max_end {
        let b = bytes[j];
        if b == b':' {
            let code = &text[start + 1..j];
            if let Some(emoji) = lookup_shortcode(code) {
                return Some((j + 1, emoji));
            }
            return None;
        }
        if !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return None;
        }
        j += 1;
    }
    None
}

/// Match `@username` against pre-resolved `opts.mentions` map (zero heap allocations).
fn try_match_mention<'a>(
    text: &str,
    start: usize,
    opts: &'a RenderOptions,
) -> Option<(usize, &'a str, &'a str)> {
    let bytes = text.as_bytes();
    let mut j = start + 1;
    let limit = (start + 1 + 32).min(bytes.len());
    while j < limit && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    let uname_len = j - (start + 1);
    if uname_len < 3 {
        return None;
    }
    if j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        return None;
    }
    let mut lower_buf = [0u8; 32];
    for (idx, &b) in bytes[start + 1..j].iter().enumerate() {
        lower_buf[idx] = b.to_ascii_lowercase();
    }
    let lower = std::str::from_utf8(&lower_buf[..uname_len]).ok()?;
    let target = opts.mentions.get(lower)?;
    if target.username.is_empty() {
        return None;
    }
    Some((j, target.username.as_str(), target.href.as_str()))
}
