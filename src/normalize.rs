//! Fast OCR & document Markdown normalizer (`scribbly_md::normalize_markdown`).
//!
//! Designed for OCR document pipelines and LLM output cleanup:
//! - Strips UTF-8 BOM, normalizes CRLF/CR -> LF, trims trailing spaces (preserving 2-space hard breaks).
//! - Collapses 3+ blank lines to a single blank line outside fenced code blocks.
//! - Fixes missing spaces after ATX `#` headings (`##Summary` -> `## Summary`).
//! - Repairs ragged GFM tables (pads/normalizes column counts, fixes malformed OCR separator rows,
//!   ensures outer pipes for clean readability).
//! - Auto-closes unclosed fenced code blocks at EOF so truncated output never swallows later sections.

/// Normalize and repair Markdown text (safe for both clean GFM and noisy OCR output).
pub fn normalize_markdown(input: &str) -> String {
    let stripped = input.strip_prefix('\u{feff}').unwrap_or(input);
    if stripped.trim().is_empty() {
        return String::new();
    }

    // 1. Line-end & OCR Unicode normalization (single allocation only if needed):
    //    normalizes CRLF/CR -> LF, expands PDF ligatures (fi/fl/ff/ffi/ffl), replaces NBSP
    //    with regular spaces, and strips zero-width invisible characters.
    let owned_clean;
    let needs_preclean = stripped.contains('\r')
        || stripped.contains('\u{00a0}')
        || stripped.contains('\u{200b}')
        || stripped.contains('\u{200c}')
        || stripped.contains('\u{200d}')
        || stripped.contains('\u{fb00}')
        || stripped.contains('\u{fb01}')
        || stripped.contains('\u{fb02}')
        || stripped.contains('\u{fb03}')
        || stripped.contains('\u{fb04}')
        || (!stripped.is_ascii() && stripped.chars().any(crate::escape::is_dangerous_invisible));
    let src = if needs_preclean {
        let mut s = String::with_capacity(stripped.len());
        let mut chars = stripped.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    s.push('\n');
                }
                '\u{00a0}' => s.push(' '),
                '\u{200b}' | '\u{200c}' | '\u{200d}' => {}
                c if crate::escape::is_dangerous_invisible(c) => {}
                '\u{fb00}' => s.push_str("ff"),
                '\u{fb01}' => s.push_str("fi"),
                '\u{fb02}' => s.push_str("fl"),
                '\u{fb03}' => s.push_str("ffi"),
                '\u{fb04}' => s.push_str("ffl"),
                other => s.push(other),
            }
        }
        owned_clean = s;
        owned_clean.as_str()
    } else {
        stripped
    };

    let raw_lines: Vec<&str> = src.lines().collect();
    let n = raw_lines.len();
    let mut out_lines: Vec<String> = Vec::with_capacity(n + 4);

    let mut in_fence = false;
    let mut fence_char = b'`';
    let mut fence_len = 0usize;
    let mut blank_run = 0usize;
    let mut i = 0usize;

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
                    blank_run = 0;
                    out_lines.push(line.trim_end().to_string());
                    i += 1;
                    continue;
                } else if fc == fence_char
                    && run >= fence_len
                    && trimmed_start[run..].trim().is_empty()
                {
                    in_fence = false;
                    blank_run = 0;
                    out_lines.push(line.trim_end().to_string());
                    i += 1;
                    continue;
                }
            }
        }

        if in_fence {
            out_lines.push(line.to_string());
            i += 1;
            continue;
        }

        // Collapse excessive blank lines outside code fences
        if line.trim().is_empty() {
            if !out_lines.is_empty() && blank_run == 0 {
                out_lines.push(String::new());
                blank_run = 1;
            }
            i += 1;
            continue;
        }
        blank_run = 0;

        // Safe OCR soft-hyphen de-hyphenation: rejoin `docu-\nment` when the next line starts
        // with a lowercase ASCII letter (outside code fences, tables, headings, and lists).
        if i + 1 < n
            && is_ocr_hyphen_wrap(line, raw_lines[i + 1])
            && !looks_like_table_row(line)
            && !trimmed_start.starts_with('#')
        {
            let mut merged = line.trim_end().trim_end_matches('-').to_string();
            let mut next_idx = i + 1;
            merged.push_str(raw_lines[next_idx].trim_start());
            while next_idx + 1 < n && is_ocr_hyphen_wrap(&merged, raw_lines[next_idx + 1]) {
                merged = merged.trim_end().trim_end_matches('-').to_string();
                next_idx += 1;
                merged.push_str(raw_lines[next_idx].trim_start());
            }
            out_lines.push(merged);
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
            repair_table_block(&raw_lines[start..end], &mut out_lines);
            i = end;
            continue;
        }

        // Fix malformed ATX heading without space (`##Heading` -> `## Heading`, skipping `#hashtag` / `#123`)
        if let Some(fixed_heading) = fix_missing_heading_space(line) {
            out_lines.push(fixed_heading);
            i += 1;
            continue;
        }

        // Preserve intentional 2-space Markdown hard breaks; trim stray single trailing space
        let cleaned = if line.ends_with("  ") {
            let body = line.trim_end();
            format!("{body}  ")
        } else {
            line.trim_end().to_string()
        };
        out_lines.push(cleaned);
        i += 1;
    }

    // Auto-close dangling fenced code block at EOF
    if in_fence {
        let ch = fence_char as char;
        out_lines.push(std::iter::repeat_n(ch, fence_len).collect());
    }

    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }

    out_lines.join("\n")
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

/// Split a table row into cells without splitting on escaped `\|` or pipes inside `` `...` ``.
fn split_table_cells(line: &str) -> Vec<String> {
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
            cells.push(t[start..i].trim().to_string());
            start = i + 1;
        }
        i += 1;
    }
    cells.push(t[start..].trim().to_string());
    cells
}

fn repair_table_block(rows: &[&str], out: &mut Vec<String>) {
    let header_cells = split_table_cells(rows[0]);
    let sep_cells = split_table_cells(rows[1]);
    let mut body_parsed: Vec<Vec<String>> =
        rows[2..].iter().map(|r| split_table_cells(r)).collect();

    // Target column count = max(header, body rows) so no OCR data cells are ever dropped
    let mut col_count = header_cells.len().max(1);
    for r in &body_parsed {
        col_count = col_count.max(r.len());
    }

    let mut header = header_cells;
    header.resize_with(col_count, String::new);
    out.push(format!("| {} |", header.join(" | ")));

    // Normalize separator cells preserving `:---`, `:---:`, `---:` alignments
    let mut norm_sep = Vec::with_capacity(col_count);
    for c in 0..col_count {
        let raw = sep_cells.get(c).map(String::as_str).unwrap_or("---").trim();
        let left = raw.starts_with(':');
        let right = raw.ends_with(':');
        let token = match (left, right) {
            (true, true) => ":---:",
            (true, false) => ":---",
            (false, true) => "---:",
            (false, false) => "---",
        };
        norm_sep.push(token);
    }
    out.push(format!("| {} |", norm_sep.join(" | ")));

    for row in &mut body_parsed {
        row.resize_with(col_count, String::new);
        out.push(format!("| {} |", row.join(" | ")));
    }
}

fn fix_missing_heading_space(line: &str) -> Option<String> {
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
        Some(format!("{} {}", &trimmed[..hashes], &trimmed[hashes..]))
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
