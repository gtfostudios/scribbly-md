//! Fast OCR & document Markdown normalizer (`scribbly_md::normalize_markdown`).
//!
//! Designed for OCR document pipelines and LLM output cleanup:
//! - Strips UTF-8 BOM, normalizes CRLF/CR -> LF, trims trailing spaces (preserving 2-space hard breaks).
//! - Collapses 3+ blank lines to a single blank line outside fenced code blocks.
//! - Fixes missing spaces after ATX `#` headings (`##Summary` -> `## Summary`).
//! - Repairs ragged GFM tables (pads/normalizes column counts, fixes malformed OCR separator rows,
//!   ensures outer pipes for clean readability).
//! - Auto-closes unclosed fenced code blocks at EOF so truncated output never swallows later sections.

use std::borrow::Cow;

use crate::escape::dangerous_invisible_utf8_len;
use crate::simd::scan_non_ascii_or_byte;

/// Single-pass SIMD pre-cleaner replacing CRLF/CR -> LF, NBSP -> space, expanding PDF ligatures
/// (fi/fl/ff/ffi/ffl), and stripping zero-width & Bidi/Tag smuggling characters.
/// Allocates nothing when the input already has clean LF endings and no OCR/invisible characters.
fn preclean_ocr_unicode(stripped: &str) -> Cow<'_, str> {
    let bytes = stripped.as_bytes();
    let len = bytes.len();
    let mut i = scan_non_ascii_or_byte(bytes, b'\r', 0);
    if i >= len {
        return Cow::Borrowed(stripped);
    }

    let mut out: Option<String> = None;
    let mut last = 0usize;

    while i < len {
        let b = bytes[i];
        let (skip, repl): (usize, &str) = match b {
            b'\r' => {
                let s = if i + 1 < len && bytes[i + 1] == b'\n' {
                    2
                } else {
                    1
                };
                (s, "\n")
            }
            // U+00A0 NBSP -> C2 A0
            0xC2 if i + 1 < len && bytes[i + 1] == 0xA0 => (2, " "),
            // U+200B..=U+200D ZWSP/ZWNJ/ZWJ -> E2 80 8B..=8D, plus Bidi overrides/isolates
            0xE2 if i + 2 < len => {
                if bytes[i + 1] == 0x80 && (0x8B..=0x8D).contains(&bytes[i + 2]) {
                    (3, "")
                } else {
                    let d = dangerous_invisible_utf8_len(bytes, i);
                    (d, "")
                }
            }
            // U+FB00..=U+FB04 PDF ligatures -> EF AC 80..=84
            0xEF if i + 2 < len && bytes[i + 1] == 0xAC => match bytes[i + 2] {
                0x80 => (3, "ff"),
                0x81 => (3, "fi"),
                0x82 => (3, "fl"),
                0x83 => (3, "ffi"),
                0x84 => (3, "ffl"),
                _ => (0, ""),
            },
            // U+E0000..=U+E007F Unicode Tags
            0xF3 => (dangerous_invisible_utf8_len(bytes, i), ""),
            _ => (0, ""),
        };

        if skip > 0 {
            let buf = out.get_or_insert_with(|| String::with_capacity(len));
            if i > last {
                buf.push_str(&stripped[last..i]);
            }
            if !repl.is_empty() {
                buf.push_str(repl);
            }
            i += skip;
            last = i;
        } else {
            // Skip remaining continuation bytes of this non-ASCII scalar value.
            i += 1;
            while i < len && (bytes[i] & 0xC0) == 0x80 {
                i += 1;
            }
        }
        i = scan_non_ascii_or_byte(bytes, b'\r', i);
    }

    match out {
        Some(mut buf) => {
            if last < len {
                buf.push_str(&stripped[last..]);
            }
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(stripped),
    }
}

/// Normalize and repair Markdown text (safe for both clean GFM and noisy OCR output).
pub fn normalize_markdown(input: &str) -> String {
    let stripped = input.strip_prefix('\u{feff}').unwrap_or(input);
    if stripped.trim().is_empty() {
        return String::new();
    }

    // 1. Single-pass SIMD line-end & OCR Unicode pre-clean (zero-alloc on clean inputs).
    let precleaned = preclean_ocr_unicode(stripped);
    let src = precleaned.as_ref();

    // 2. Single pre-allocated output string (avoids O(lines) Vec<String> heap allocations).
    let raw_lines: Vec<&str> = src.lines().collect();
    let n = raw_lines.len();
    let mut out = String::with_capacity(src.len() + 32);
    let mut has_content = false;
    let mut pending_blank = false;

    let mut in_fence = false;
    let mut fence_char = b'`';
    let mut fence_len = 0usize;
    let mut i = 0usize;

    #[inline]
    fn push_line(out: &mut String, has_content: &mut bool, pending_blank: &mut bool, line: &str) {
        if *has_content {
            out.push('\n');
            if *pending_blank {
                out.push('\n');
                *pending_blank = false;
            }
        }
        out.push_str(line);
        *has_content = true;
    }

    while i < n {
        let line = raw_lines[i];
        let trimmed_start = line.trim_start();
        let tb = trimmed_start.as_bytes();

        // Track fenced code blocks verbatim
        if tb.len() >= 3 && (tb[0] == b'`' || tb[0] == b'~') {
            let fc = tb[0];
            let run = tb.iter().take_while(|&&c| c == fc).count();
            if run >= 3 {
                if !in_fence {
                    in_fence = true;
                    fence_char = fc;
                    fence_len = run;
                    push_line(
                        &mut out,
                        &mut has_content,
                        &mut pending_blank,
                        line.trim_end(),
                    );
                    i += 1;
                    continue;
                } else if fc == fence_char
                    && run >= fence_len
                    && trimmed_start[run..].trim().is_empty()
                {
                    in_fence = false;
                    push_line(
                        &mut out,
                        &mut has_content,
                        &mut pending_blank,
                        line.trim_end(),
                    );
                    i += 1;
                    continue;
                }
            }
        }

        if in_fence {
            push_line(&mut out, &mut has_content, &mut pending_blank, line);
            i += 1;
            continue;
        }

        // Collapse excessive blank lines outside code fences (defer emission to drop trailing blanks)
        if line.trim().is_empty() {
            if has_content {
                pending_blank = true;
            }
            i += 1;
            continue;
        }

        // Safe OCR soft-hyphen de-hyphenation: rejoin `docu-\nment` when the next line starts
        // with a lowercase ASCII letter (outside code fences, tables, headings, and lists).
        if i + 1 < n
            && is_ocr_hyphen_wrap(line, raw_lines[i + 1])
            && !looks_like_table_row(line)
            && !trimmed_start.starts_with('#')
        {
            if has_content {
                out.push('\n');
                if pending_blank {
                    out.push('\n');
                    pending_blank = false;
                }
            }
            let merged_start = out.len();
            out.push_str(line.trim_end().trim_end_matches('-'));
            let mut next_idx = i + 1;
            out.push_str(raw_lines[next_idx].trim_start());
            while next_idx + 1 < n
                && is_ocr_hyphen_wrap(&out[merged_start..], raw_lines[next_idx + 1])
            {
                let trimmed_len = out[merged_start..].trim_end().trim_end_matches('-').len();
                out.truncate(merged_start + trimmed_len);
                next_idx += 1;
                out.push_str(raw_lines[next_idx].trim_start());
            }
            has_content = true;
            i = next_idx + 1;
            continue;
        }

        // Detect and repair contiguous pipe-table blocks (header + separator + body rows)
        if i + 1 < n && looks_like_table_row(line) && looks_like_table_sep(raw_lines[i + 1]) {
            let start = i;
            let mut end = i + 2;
            while end < n && looks_like_table_row(raw_lines[end]) {
                end += 1;
            }
            repair_table_block(
                &raw_lines[start..end],
                &mut out,
                &mut has_content,
                &mut pending_blank,
            );
            i = end;
            continue;
        }

        // Fix malformed ATX heading without space (`##Heading` -> `## Heading`, skipping `#hashtag` / `#123`)
        if let Some((hashes, rest)) = split_missing_heading_space(line) {
            if has_content {
                out.push('\n');
                if pending_blank {
                    out.push('\n');
                    pending_blank = false;
                }
            }
            out.push_str(hashes);
            out.push(' ');
            out.push_str(rest);
            has_content = true;
            i += 1;
            continue;
        }

        // Preserve intentional 2-space Markdown hard breaks; trim stray single trailing space
        if has_content {
            out.push('\n');
            if pending_blank {
                out.push('\n');
                pending_blank = false;
            }
        }
        if line.ends_with("  ") {
            out.push_str(line.trim_end());
            out.push_str("  ");
        } else {
            out.push_str(line.trim_end());
        }
        has_content = true;
        i += 1;
    }

    // Auto-close dangling fenced code block at EOF
    if in_fence {
        if has_content {
            out.push('\n');
        }
        for _ in 0..fence_len {
            out.push(fence_char as char);
        }
    }

    out
}

fn looks_like_table_row(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.contains('|') && !t.starts_with('>')
}

/// Permissive OCR table separator detector (handles `-`, `=`, `:`, `|`, spaces).
fn looks_like_table_sep(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || !t.contains('|') || !(t.contains('-') || t.contains('=')) {
        return false;
    }
    t.bytes()
        .all(|b| matches!(b, b'|' | b'-' | b'=' | b':' | b' ' | b'\t'))
}

/// Split a table row into borrowed trimmed cell slices without splitting on escaped `\|` or pipes
/// inside `` `...` ``.
fn split_table_cells(line: &str) -> Vec<&str> {
    let mut t = line.trim();
    if let Some(stripped) = t.strip_prefix('|') {
        t = stripped;
    }
    if t.ends_with('|') && !t.ends_with("\\|") {
        t = &t[..t.len() - 1];
    }

    let mut cells = Vec::new();
    let bytes = t.as_bytes();
    let mut i = 0usize;
    let mut start = 0usize;
    let mut in_code = false;
    let mut tick_run = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'|' {
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if !in_code {
                in_code = true;
                tick_run = run;
            } else if run == tick_run {
                in_code = false;
                tick_run = 0;
            }
            i += run;
            continue;
        }
        if !in_code && bytes[i] == b'|' {
            cells.push(t[start..i].trim());
            start = i + 1;
        }
        i += 1;
    }
    cells.push(t[start..].trim());
    cells
}

fn repair_table_block(
    rows: &[&str],
    out: &mut String,
    has_content: &mut bool,
    pending_blank: &mut bool,
) {
    let header_cells = split_table_cells(rows[0]);
    let sep_cells = split_table_cells(rows[1]);
    let body_parsed: Vec<Vec<&str>> = rows[2..].iter().map(|r| split_table_cells(r)).collect();

    // Target column count = max(header, body rows) so no OCR data cells are ever dropped
    let mut col_count = header_cells.len().max(1);
    for r in &body_parsed {
        col_count = col_count.max(r.len());
    }

    let write_row =
        |out: &mut String, has_content: &mut bool, pending_blank: &mut bool, cells: &[&str]| {
            if *has_content {
                out.push('\n');
                if *pending_blank {
                    out.push('\n');
                    *pending_blank = false;
                }
            }
            out.push('|');
            for c in 0..col_count {
                out.push(' ');
                if let Some(&cell) = cells.get(c) {
                    out.push_str(cell);
                }
                out.push_str(" |");
            }
            *has_content = true;
        };

    write_row(out, has_content, pending_blank, &header_cells);

    // Normalize separator cells preserving `:---`, `:---:`, `---:` alignments
    if *has_content {
        out.push('\n');
    }
    out.push('|');
    for c in 0..col_count {
        let raw = sep_cells.get(c).copied().unwrap_or("---").trim();
        let left = raw.starts_with(':');
        let right = raw.ends_with(':');
        let token = match (left, right) {
            (true, true) => " :---: |",
            (true, false) => " :--- |",
            (false, true) => " ---: |",
            (false, false) => " --- |",
        };
        out.push_str(token);
    }

    for row in &body_parsed {
        write_row(out, has_content, pending_blank, row);
    }
}

fn split_missing_heading_space(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    let bytes = trimmed.as_bytes();
    let hashes = bytes.iter().take_while(|&&b| b == b'#').count();
    // Only repair ##..###### without space (skip single `#hashtag` / `#123` to avoid false positives)
    if !(2..=6).contains(&hashes) {
        return None;
    }
    let next = *bytes.get(hashes)?;
    if next == b' ' || next == b'\t' || next == b'#' {
        return None;
    }
    if next.is_ascii_alphabetic() {
        Some((&trimmed[..hashes], &trimmed[hashes..]))
    } else {
        None
    }
}

/// True when `line` ends with `<letter>-` (a soft OCR line-wrap hyphen, not `--` or list bullet)
/// and `next_line` begins with a lowercase ASCII letter.
fn is_ocr_hyphen_wrap(line: &str, next_line: &str) -> bool {
    let t = line.trim_end();
    let bytes = t.as_bytes();
    if bytes.len() < 3 || bytes[bytes.len() - 1] != b'-' {
        return false;
    }
    if !bytes[bytes.len() - 2].is_ascii_alphabetic() {
        return false;
    }
    let next_trim = next_line.trim_start();
    next_trim
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_lowercase())
}
