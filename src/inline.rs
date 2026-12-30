//! Single-pass SIMD-jumping inline Markdown text scanner:
//! handles `||spoiler||` (including cross-event open/close tokens), `:emoji:` shortcodes,
//! verified `@mentions`, `[[wikilinks]]`, and inline bare `http(s)://` URL autolinking strictly
//! inside text events (never inside code blocks, inline code, or active `<a>` links).
//!
//! Uses runtime-dispatched SIMD (`simd.rs`) to jump strictly between active trigger bytes
//! (`|`, `:`, `@`, `[`), anchoring bare `http(s)://` detection on `://` so plain prose is
//! never inspected byte-by-byte even when a paragraph contains colons, URLs, or emojis.

use crate::emoji::lookup_shortcode;
use crate::escape::{is_safe_url, push_escaped, push_escaped_href, push_escaped_text};
use crate::simd::{find_subslice, scan_any2, scan_any3, scan_any4, scan_byte};
use crate::{OutputStyle, RenderOptions};

pub const SPOILER_OPEN_SEMANTIC_HTML: &str =
    "<span class=\"scribbly-spoiler\" role=\"button\" tabindex=\"0\" aria-expanded=\"false\">";
pub const SPOILER_CLOSE_SEMANTIC_HTML: &str = "</span>";
pub const SPOILER_OPEN_UTILITY_HTML: &str = "<button type=\"button\" class=\"scribbly-spoiler-btn\" data-scribbly-spoiler=\"true\" aria-expanded=\"false\" aria-label=\"Reveal spoiler\"><span class=\"scribbly-spoiler-text\">";
pub const SPOILER_CLOSE_UTILITY_HTML: &str = "</span></button>";

/// Document-level SIMD pre-scan hints so events skip triggers proven absent from the whole doc.
#[derive(Debug, Clone, Copy)]
pub struct DocInlineHints {
    pub has_spoilers: bool,
    pub has_colon: bool,
    pub has_mentions: bool,
    pub has_wikilinks: bool,
}

impl DocInlineHints {
    #[inline]
    pub fn scan(src: &str, opts: &RenderOptions) -> Self {
        let bytes = src.as_bytes();
        let len = bytes.len();
        Self {
            has_spoilers: opts.spoilers && find_subslice(bytes, b"||").is_some(),
            has_colon: (opts.emoji_shortcodes || opts.autolink_urls)
                && scan_byte(bytes, b':', 0) < len,
            has_mentions: !opts.mentions.is_empty() && scan_byte(bytes, b'@', 0) < len,
            has_wikilinks: opts.wikilinks && find_subslice(bytes, b"[[").is_some(),
        }
    }
}

#[inline]
pub fn spoiler_close_tag(style: OutputStyle) -> &'static str {
    match style {
        OutputStyle::Semantic => SPOILER_CLOSE_SEMANTIC_HTML,
        OutputStyle::Utility => SPOILER_CLOSE_UTILITY_HTML,
    }
}

#[inline]
fn push_spoiler_open(out: &mut String, opts: &RenderOptions) {
    if opts.class_overrides.is_empty() || !opts.class_overrides.contains_key("spoiler") {
        let open = match opts.output_style {
            OutputStyle::Semantic => SPOILER_OPEN_SEMANTIC_HTML,
            OutputStyle::Utility => SPOILER_OPEN_UTILITY_HTML,
        };
        out.push_str(open);
        return;
    }
    match opts.output_style {
        OutputStyle::Semantic => {
            out.push_str("<span");
            opts.push_class_attr(out, "spoiler", Some("scribbly-spoiler"), None);
            out.push_str(" role=\"button\" tabindex=\"0\" aria-expanded=\"false\">");
        }
        OutputStyle::Utility => {
            out.push_str("<button type=\"button\"");
            opts.push_class_attr(out, "spoiler", None, Some("scribbly-spoiler-btn"));
            out.push_str(" data-scribbly-spoiler=\"true\" aria-expanded=\"false\" aria-label=\"Reveal spoiler\"><span class=\"scribbly-spoiler-text\">");
        }
    }
}

#[inline]
fn next_trigger(
    bytes: &[u8],
    start: usize,
    need_pipe: bool,
    need_colon: bool,
    need_at: bool,
    need_bracket: bool,
) -> usize {
    match (need_pipe, need_colon, need_at, need_bracket) {
        (false, false, false, false) => bytes.len(),
        (true, false, false, false) => scan_byte(bytes, b'|', start),
        (false, true, false, false) => scan_byte(bytes, b':', start),
        (false, false, true, false) => scan_byte(bytes, b'@', start),
        (false, false, false, true) => scan_byte(bytes, b'[', start),
        (true, true, false, false) => scan_any2(bytes, b'|', b':', start),
        (true, false, true, false) => scan_any2(bytes, b'|', b'@', start),
        (true, false, false, true) => scan_any2(bytes, b'|', b'[', start),
        (false, true, true, false) => scan_any2(bytes, b':', b'@', start),
        (false, true, false, true) => scan_any2(bytes, b':', b'[', start),
        (false, false, true, true) => scan_any2(bytes, b'@', b'[', start),
        (true, true, true, false) => scan_any3(bytes, b'|', b':', b'@', start),
        (true, true, false, true) => scan_any3(bytes, b'|', b':', b'[', start),
        (true, false, true, true) => scan_any3(bytes, b'|', b'@', b'[', start),
        (false, true, true, true) => scan_any3(bytes, b':', b'@', b'[', start),
        (true, true, true, true) => scan_any4(bytes, b'|', b':', b'@', b'[', start),
    }
}

/// Render plain text with inline extensions, supporting cross-event `||...||` spoilers.
///
/// `spoiler_open` tracks whether an opening `||` was emitted in an earlier `Event::Text` within
/// the current block, and `has_later_spoiler_delim` indicates whether a matching closing `||`
/// exists in a subsequent `Event::Text` of the same block (so an unmatched `||` stays literal).
#[inline]
pub fn push_inline_text(
    out: &mut String,
    text: &str,
    opts: &RenderOptions,
    hints: DocInlineHints,
    in_link: bool,
    spoiler_open: &mut bool,
    has_later_spoiler_delim: bool,
) {
    let bytes = text.as_bytes();
    let need_pipe = hints.has_spoilers && !in_link;
    let need_colon = hints.has_colon && (opts.emoji_shortcodes || (!in_link && opts.autolink_urls));
    let need_at = hints.has_mentions && !in_link;
    let need_bracket = hints.has_wikilinks && !in_link;

    let first = next_trigger(bytes, 0, need_pipe, need_colon, need_at, need_bracket);
    if first >= bytes.len() {
        push_escaped_text(out, text);
        return;
    }

    scan_segment(
        out,
        text,
        opts,
        hints,
        in_link,
        true,
        first,
        spoiler_open,
        has_later_spoiler_delim,
    );
}

#[allow(clippy::too_many_arguments)]
fn scan_segment(
    out: &mut String,
    text: &str,
    opts: &RenderOptions,
    hints: DocInlineHints,
    in_link: bool,
    allow_spoilers: bool,
    first_trigger: usize,
    spoiler_open: &mut bool,
    has_later_spoiler_delim: bool,
) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = first_trigger;
    let mut plain_start = 0usize;
    // Short-circuit guards to keep unclosed `||` or `[[` strictly O(n) against DoS payloads.
    let mut no_more_spoilers = !allow_spoilers || !hints.has_spoilers || in_link;
    let mut no_more_wikilinks = !hints.has_wikilinks || in_link;
    let need_colon = hints.has_colon && (opts.emoji_shortcodes || (!in_link && opts.autolink_urls));
    let need_at = hints.has_mentions && !in_link;

    while i < len {
        let b = bytes[i];

        // 1. Inline spoiler delimiter: `||`
        if b == b'|'
            && allow_spoilers
            && hints.has_spoilers
            && !in_link
            && i + 1 < len
            && bytes[i + 1] == b'|'
        {
            let spoiler_close_html = spoiler_close_tag(opts.output_style);
            if *spoiler_open {
                if i > plain_start {
                    push_escaped_text(out, &text[plain_start..i]);
                }
                out.push_str(spoiler_close_html);
                *spoiler_open = false;
                i += 2;
                plain_start = i;
                i = next_trigger(
                    bytes,
                    i,
                    !no_more_spoilers || *spoiler_open,
                    need_colon,
                    need_at,
                    !no_more_wikilinks,
                );
                continue;
            }
            if !no_more_spoilers {
                if let Some(close_rel) = find_spoiler_close(&text[i + 2..]) {
                    let inner = &text[i + 2..i + 2 + close_rel];
                    if !inner.is_empty() {
                        if i > plain_start {
                            push_escaped_text(out, &text[plain_start..i]);
                        }
                        push_spoiler_open(out, opts);
                        let inner_first = next_trigger(
                            inner.as_bytes(),
                            0,
                            false,
                            need_colon,
                            need_at,
                            !no_more_wikilinks,
                        );
                        if inner_first >= inner.len() {
                            push_escaped_text(out, inner);
                        } else {
                            let mut dummy = false;
                            scan_segment(
                                out,
                                inner,
                                opts,
                                hints,
                                in_link,
                                false,
                                inner_first,
                                &mut dummy,
                                false,
                            );
                        }
                        out.push_str(spoiler_close_html);
                        i = i + 2 + close_rel + 2;
                        plain_start = i;
                        i = next_trigger(
                            bytes,
                            i,
                            !no_more_spoilers,
                            need_colon,
                            need_at,
                            !no_more_wikilinks,
                        );
                        continue;
                    }
                } else {
                    no_more_spoilers = true;
                    if has_later_spoiler_delim {
                        if i > plain_start {
                            push_escaped_text(out, &text[plain_start..i]);
                        }
                        push_spoiler_open(out, opts);
                        *spoiler_open = true;
                        i += 2;
                        plain_start = i;
                        i = next_trigger(bytes, i, true, need_colon, need_at, !no_more_wikilinks);
                        continue;
                    }
                }
            }
        }

        // 2. Colon triggers: bare `http(s)://` autolink (anchored on `://`) OR `:shortcode:` emoji
        if b == b':' {
            // 2a. Bare URL autolink: check for `http://` or `https://` ending at this `:`
            if !in_link
                && opts.autolink_urls
                && i + 2 < len
                && bytes[i + 1] == b'/'
                && bytes[i + 2] == b'/'
            {
                let url_start = if i >= 5
                    && i - 5 >= plain_start
                    && bytes[i - 5..i].eq_ignore_ascii_case(b"https")
                    && (i == 5 || is_url_boundary_prev(bytes[i - 6]))
                {
                    Some(i - 5)
                } else if i >= 4
                    && i - 4 >= plain_start
                    && bytes[i - 4..i].eq_ignore_ascii_case(b"http")
                    && (i == 4 || is_url_boundary_prev(bytes[i - 5]))
                {
                    Some(i - 4)
                } else {
                    None
                };

                if let Some(us) = url_start {
                    if let Some((end_idx, clean_url)) = try_match_bare_url(text, us) {
                        if us > plain_start {
                            push_escaped_text(out, &text[plain_start..us]);
                        }
                        out.push_str("<a href=\"");
                        push_escaped_href(out, clean_url);
                        out.push('"');
                        opts.push_class_attr(out, "link", None, Some("scribbly-link"));
                        out.push_str(" target=\"_blank\" rel=\"noopener noreferrer\">");
                        push_escaped_text(out, clean_url);
                        out.push_str("</a>");
                        i = end_idx;
                        plain_start = i;
                        i = next_trigger(
                            bytes,
                            i,
                            !no_more_spoilers || *spoiler_open,
                            need_colon,
                            need_at,
                            !no_more_wikilinks,
                        );
                        continue;
                    }
                }
            }

            // 2b. Emoji shortcode: `:shortcode:`
            if opts.emoji_shortcodes && i + 4 < len {
                if let Some((end_idx, emoji_str)) = try_match_emoji(text, i) {
                    if i > plain_start {
                        push_escaped_text(out, &text[plain_start..i]);
                    }
                    out.push_str(emoji_str);
                    i = end_idx;
                    plain_start = i;
                    i = next_trigger(
                        bytes,
                        i,
                        !no_more_spoilers || *spoiler_open,
                        need_colon,
                        need_at,
                        !no_more_wikilinks,
                    );
                    continue;
                }
            }
        }

        // 3. Optional `[[Page]]` or `[[Page|Label]]` wikilink
        if b == b'[' && !no_more_wikilinks && i + 1 < len && bytes[i + 1] == b'[' {
            match try_match_wikilink(text, i) {
                WikilinkMatch::Matched(end_idx, slug, label) => {
                    if i > plain_start {
                        push_escaped_text(out, &text[plain_start..i]);
                    }
                    out.push_str("<a href=\"");
                    push_escaped_href(out, &slug);
                    out.push('"');
                    opts.push_class_attr(out, "wikilink", Some("wikilink"), Some("wikilink"));
                    out.push('>');
                    push_escaped_text(out, label);
                    out.push_str("</a>");
                    i = end_idx;
                    plain_start = i;
                    i = next_trigger(
                        bytes,
                        i,
                        !no_more_spoilers || *spoiler_open,
                        need_colon,
                        need_at,
                        !no_more_wikilinks,
                    );
                    continue;
                }
                WikilinkMatch::NoClosingDelim => {
                    no_more_wikilinks = true;
                }
                WikilinkMatch::Invalid => {}
            }
        }

        // 4. Verified @mention: `(?<![A-Za-z0-9_/])@([A-Za-z0-9_]{3,32})\b`
        if b == b'@' && need_at {
            let prev_ok = i == 0 || {
                let p = bytes[i - 1];
                !(p.is_ascii_alphanumeric() || p == b'_' || p == b'/')
            };
            if prev_ok {
                if let Some((end_idx, username, href)) = try_match_mention(text, i, opts) {
                    if i > plain_start {
                        push_escaped_text(out, &text[plain_start..i]);
                    }
                    out.push_str("<a href=\"");
                    push_escaped_href(out, href);
                    out.push('"');
                    opts.push_class_attr(
                        out,
                        "mention",
                        Some("scribbly-mention"),
                        Some("scribbly-mention"),
                    );
                    out.push_str(" data-scribbly-mention=\"");
                    push_escaped(out, username);
                    out.push_str("\">@");
                    push_escaped_text(out, username);
                    out.push_str("</a>");
                    i = end_idx;
                    plain_start = i;
                    i = next_trigger(
                        bytes,
                        i,
                        !no_more_spoilers || *spoiler_open,
                        need_colon,
                        need_at,
                        !no_more_wikilinks,
                    );
                    continue;
                }
            }
        }

        i = next_trigger(
            bytes,
            i + 1,
            !no_more_spoilers || *spoiler_open,
            need_colon,
            need_at,
            !no_more_wikilinks,
        );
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
    let Some(close_rel) = find_subslice(rest.as_bytes(), b"]]") else {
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

/// Find closing `||` on the same line (disallowing single `|` and `\n` inside) using SIMD.
#[inline]
fn find_spoiler_close(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let pos = scan_any2(bytes, b'|', b'\n', 0);
    if pos + 1 < bytes.len() && bytes[pos] == b'|' && bytes[pos + 1] == b'|' && pos > 0 {
        Some(pos)
    } else {
        None
    }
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
