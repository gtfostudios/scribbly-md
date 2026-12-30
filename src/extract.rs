//! Streaming Markdown extractors for `scribbly-md`:
//! - `extract_plain_text`: TTS and full-text search clean prose (strips syntax,
//!   URLs, raw HTML, and fenced code blocks while preserving readable labels and emojis).
//! - `extract_toc`: Deterministic heading outline matching `renderer.rs` `id="..."` anchors
//!   (powers table-of-contents scrollspy and OCR/Docs outlines).
//! - `chunk_markdown`: Heading-aware RAG chunker for OCR pipelines and LLM retrieval.

use std::collections::HashMap;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::Serialize;

use crate::emoji::lookup_shortcode;
use crate::simd::{count_utf8_chars, scan_any2, scan_any3};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Frontmatter {
    /// `"yaml"` for `---` blocks or `"toml"` for `+++` blocks.
    pub format: String,
    /// Raw frontmatter content between the delimiters.
    pub raw: String,
}

/// Extract leading YAML (`---`) or TOML (`+++`) frontmatter from Markdown.
pub fn extract_frontmatter(input: &str) -> Option<Frontmatter> {
    let trimmed = input.strip_prefix('\u{feff}').unwrap_or(input);
    let opts = Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
    let mut format: Option<&'static str> = None;
    let mut raw = String::new();
    let mut in_meta = false;

    for ev in Parser::new_ext(trimmed, opts) {
        match ev {
            Event::Start(Tag::MetadataBlock(kind)) => {
                in_meta = true;
                format = Some(match kind {
                    pulldown_cmark::MetadataBlockKind::YamlStyle => "yaml",
                    pulldown_cmark::MetadataBlockKind::PlusesStyle => "toml",
                });
            }
            Event::Text(t) if in_meta => raw.push_str(&t),
            Event::End(TagEnd::MetadataBlock(_)) => break,
            _ if !in_meta => break,
            _ => {}
        }
    }

    format.map(|f| Frontmatter {
        format: f.to_string(),
        raw,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TocEntry {
    pub level: u8,
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarkdownChunk {
    pub index: usize,
    pub heading_path: Vec<String>,
    pub heading_id: Option<String>,
    pub markdown: String,
    pub plain_text: String,
    pub char_len: usize,
    /// Deterministic 64-bit FNV-1a hex digest of `markdown` for incremental RAG re-indexing.
    pub content_hash: String,
    /// UTF-8 byte start offset in the trimmed source input (section span for unsplit sections,
    /// chunk span for sub-split chunks, or body-row span for split GFM table continuations).
    pub start_byte: usize,
    /// UTF-8 byte end offset in the trimmed source input.
    pub end_byte: usize,
}

fn fnv1a_64_hex(data: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 16];
    let mut v = hash;
    for i in (0..16).rev() {
        buf[i] = HEX[(v & 0xF) as usize];
        v >>= 4;
    }
    std::str::from_utf8(&buf).unwrap_or("").to_string()
}

/// Generate a GitHub-style deterministic, deduplicated HTML anchor slug for heading text.
/// Shared by both `renderer.rs` (`<hN id="...">`) and `extract_toc()` so IDs always match 1:1.
pub fn slugify_heading(text: &str, seen: &mut HashMap<String, usize>) -> String {
    let mut base = String::with_capacity(text.len().min(64));
    let mut prev_dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !base.is_empty() && !prev_dash {
            base.push('-');
            prev_dash = true;
        }
    }
    while base.ends_with('-') {
        base.pop();
    }
    if base.is_empty() {
        base.push_str("section");
    } else if base.len() > 80 {
        base.truncate(80);
        while base.ends_with('-') {
            base.pop();
        }
    }

    let count = seen.entry(base.clone()).or_insert(0);
    *count += 1;
    if *count == 1 {
        base
    } else {
        format!("{base}-{}", *count)
    }
}

/// Streaming single-pass whitespace-collapsing writer for `extract_plain_text`.
/// Eliminates the second full-document `String` allocation and char-by-char pass.
struct PlainWriter {
    out: String,
    nl_run: u8,
    prev_space: bool,
}

impl PlainWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            out: String::with_capacity(cap),
            nl_run: 0,
            prev_space: false,
        }
    }

    #[inline]
    fn push_space(&mut self) {
        if !self.prev_space && !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push(' ');
            self.prev_space = true;
        }
    }

    #[inline]
    fn push_newline(&mut self) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        if self.nl_run < 2 && !self.out.is_empty() {
            self.out.push('\n');
            self.nl_run += 1;
        }
        self.prev_space = false;
    }

    #[inline]
    fn push_non_ws(&mut self, s: &str) {
        if !s.is_empty() {
            self.out.push_str(s);
            self.nl_run = 0;
            self.prev_space = false;
        }
    }

    /// Bulk-copy non-whitespace runs via SIMD `scan_any3(' ', '\t', '\n')` while collapsing spaces/newlines.
    #[inline]
    fn push_str_collapsed(&mut self, s: &str) {
        let bytes = s.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        while i < len {
            let ws = scan_any3(bytes, b' ', b'\t', b'\n', i);
            if ws > i {
                self.push_non_ws(&s[i..ws]);
            }
            if ws >= len {
                break;
            }
            if bytes[ws] == b'\n' {
                self.push_newline();
            } else {
                self.push_space();
            }
            i = ws + 1;
        }
    }

    fn finish(mut self) -> String {
        let trimmed_len = self.out.trim_end().len();
        self.out.truncate(trimmed_len);
        self.out
    }
}

/// Convert Markdown into clean, readable plain text for TTS and full-text search indexes.
/// Strips Markdown syntax, frontmatter, raw HTML, URLs, and fenced code blocks while preserving
/// prose, link labels, spoiler contents, and `:emoji:` Unicode characters.
pub fn extract_plain_text(input: &str) -> String {
    if input.trim().is_empty() {
        return String::new();
    }

    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;

    let mut writer = PlainWriter::with_capacity(input.len());
    let mut in_code_block = false;
    let mut in_image = false;
    let mut in_metadata = false;
    let mut first_cell_in_row = true;

    for ev in Parser::new_ext(input, opts) {
        if in_metadata {
            if matches!(ev, Event::End(TagEnd::MetadataBlock(_))) {
                in_metadata = false;
            }
            continue;
        }
        if in_code_block {
            if matches!(ev, Event::End(TagEnd::CodeBlock)) {
                in_code_block = false;
            }
            continue;
        }
        if in_image {
            if matches!(ev, Event::End(TagEnd::Image)) {
                in_image = false;
            }
            continue;
        }

        match ev {
            Event::Start(Tag::MetadataBlock(_)) => {
                in_metadata = true;
            }
            Event::Start(Tag::CodeBlock(_)) => {
                in_code_block = true;
            }
            Event::Start(Tag::Image { .. }) => {
                in_image = true;
            }
            Event::Start(Tag::TableRow | Tag::TableHead) => {
                first_cell_in_row = true;
            }
            Event::Start(Tag::TableCell) => {
                if !first_cell_in_row {
                    writer.push_non_ws(",");
                    writer.push_space();
                }
                first_cell_in_row = false;
            }
            Event::Text(txt) => {
                push_clean_plain_segment(&mut writer, &txt);
            }
            Event::Code(code) => {
                writer.push_str_collapsed(&code);
            }
            Event::SoftBreak | Event::HardBreak => {
                writer.push_space();
            }
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::BlockQuote(_)
                | TagEnd::TableRow
                | TagEnd::TableHead,
            ) => {
                writer.push_newline();
                if matches!(ev, Event::End(TagEnd::Paragraph | TagEnd::Heading(_))) {
                    writer.push_newline();
                }
            }
            _ => {}
        }
    }

    writer.finish()
}

/// Extract deterministic heading outline (`TocEntry`) matching `renderer.rs` anchor IDs.
pub fn extract_toc(input: &str) -> Vec<TocEntry> {
    if input.trim().is_empty() {
        return Vec::new();
    }

    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;

    let mut toc = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut current_level: Option<u8> = None;
    let mut current_text = String::new();

    for ev in Parser::new_ext(input, opts) {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                current_level = Some(heading_level_num(level));
                current_text.clear();
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(lvl) = current_level.take() {
                    let trimmed = current_text.trim().to_string();
                    if !trimmed.is_empty() {
                        let id = slugify_heading(&trimmed, &mut seen);
                        toc.push(TocEntry {
                            level: lvl,
                            id,
                            text: trimmed,
                        });
                    }
                }
            }
            Event::Text(t) | Event::Code(t) if current_level.is_some() => {
                current_text.push_str(&t);
            }
            Event::SoftBreak | Event::HardBreak if current_level.is_some() => {
                current_text.push(' ');
            }
            _ => {}
        }
    }

    toc
}

/// Split Markdown into heading-aware RAG chunks (preserving hierarchy breadcrumbs and never
/// splitting mid-code-fence). Sections larger than `max_chars` split cleanly on paragraph breaks.
pub fn chunk_markdown(input: &str, max_chars: usize) -> Vec<MarkdownChunk> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let limit = max_chars.clamp(200, 16_000);

    // 1. Split source into heading-anchored sections (respecting fenced code blocks)
    struct RawSection {
        heading_path: Vec<String>,
        heading_id: Option<String>,
        body: String,
        body_start_byte: usize,
        start_byte: usize,
        end_byte: usize,
    }

    let mut sections: Vec<RawSection> = Vec::new();
    let mut heading_stack: Vec<(u8, String)> = Vec::new();
    let mut seen_slugs: HashMap<String, usize> = HashMap::new();
    let mut cur_path: Vec<String> = Vec::new();
    let mut cur_id: Option<String> = None;
    let mut cur_body = String::new();
    let mut cur_start_byte: usize = 0;
    let mut cursor_byte: usize = 0;

    let mut in_fence = false;
    let mut fence_char = b'`';
    let mut fence_len = 0usize;

    for raw_line in trimmed.split_inclusive('\n') {
        let lt = raw_line.trim_start();
        let tb = lt.as_bytes();

        if tb.len() >= 3 && (tb[0] == b'`' || tb[0] == b'~') {
            let fc = tb[0];
            let run = tb.iter().take_while(|&&c| c == fc).count();
            if run >= 3 {
                if !in_fence {
                    in_fence = true;
                    fence_char = fc;
                    fence_len = run;
                } else if fc == fence_char && run >= fence_len && lt[run..].trim().is_empty() {
                    in_fence = false;
                }
            }
        }

        if !in_fence {
            if let Some((lvl, title)) = parse_atx_heading_line(lt) {
                if !cur_body.trim().is_empty() {
                    let lead = cur_body.len() - cur_body.trim_start().len();
                    sections.push(RawSection {
                        heading_path: cur_path.clone(),
                        heading_id: cur_id.clone(),
                        body: cur_body.trim().to_string(),
                        body_start_byte: cur_start_byte + lead,
                        start_byte: cur_start_byte,
                        end_byte: cursor_byte,
                    });
                    cur_body.clear();
                }
                cur_start_byte = cursor_byte;
                while heading_stack.last().is_some_and(|(l, _)| *l >= lvl) {
                    heading_stack.pop();
                }
                let slug = slugify_heading(title, &mut seen_slugs);
                heading_stack.push((lvl, title.to_string()));
                cur_path = heading_stack.iter().map(|(_, t)| t.clone()).collect();
                cur_id = Some(slug);
            }
        }

        cur_body.push_str(raw_line);
        cursor_byte += raw_line.len();
    }

    if !cur_body.trim().is_empty() {
        let lead = cur_body.len() - cur_body.trim_start().len();
        sections.push(RawSection {
            heading_path: cur_path,
            heading_id: cur_id,
            body: cur_body.trim().to_string(),
            body_start_byte: cur_start_byte + lead,
            start_byte: cur_start_byte,
            end_byte: cursor_byte,
        });
    }

    // 2. Sub-split oversized sections on blank-line paragraph boundaries (never inside fences;
    //    giant GFM tables split strictly on row boundaries with repeated header + separator rows).
    let mut chunks = Vec::new();
    for sec in sections {
        let breadcrumb = if sec.heading_path.is_empty() {
            None
        } else {
            Some(sec.heading_path.join(" > "))
        };

        let sec_chars = count_utf8_chars(sec.body.as_bytes());
        if sec_chars <= limit {
            let plain = prepend_breadcrumb(breadcrumb.as_deref(), &extract_plain_text(&sec.body));
            let content_hash = fnv1a_64_hex(sec.body.as_bytes());
            chunks.push(MarkdownChunk {
                index: chunks.len(),
                heading_path: sec.heading_path,
                heading_id: sec.heading_id,
                markdown: sec.body,
                plain_text: plain,
                char_len: sec_chars,
                content_hash,
                start_byte: sec.start_byte,
                end_byte: sec.end_byte,
            });
            continue;
        }

        let blocks = split_fence_and_table_safe_blocks(&sec.body, sec.body_start_byte, limit);
        let mut acc = String::new();
        let mut acc_chars = 0usize;
        let mut acc_start = 0usize;
        let mut acc_end = 0usize;
        for blk in blocks {
            if !acc.is_empty() && acc_chars + blk.char_len + 2 > limit {
                let md = acc.trim().to_string();
                let char_len = count_utf8_chars(md.as_bytes());
                let plain = prepend_breadcrumb(breadcrumb.as_deref(), &extract_plain_text(&md));
                let content_hash = fnv1a_64_hex(md.as_bytes());
                chunks.push(MarkdownChunk {
                    index: chunks.len(),
                    heading_path: sec.heading_path.clone(),
                    heading_id: sec.heading_id.clone(),
                    markdown: md,
                    plain_text: plain,
                    char_len,
                    content_hash,
                    start_byte: acc_start,
                    end_byte: acc_end,
                });
                acc.clear();
                acc_chars = 0;
            }
            if acc.is_empty() {
                acc_start = blk.start_byte;
            } else {
                acc.push_str("\n\n");
                acc_chars += 2;
            }
            acc_end = blk.end_byte;
            acc.push_str(&blk.text);
            acc_chars += blk.char_len;
        }
        if !acc.trim().is_empty() {
            let md = acc.trim().to_string();
            let char_len = count_utf8_chars(md.as_bytes());
            let plain = prepend_breadcrumb(breadcrumb.as_deref(), &extract_plain_text(&md));
            let content_hash = fnv1a_64_hex(md.as_bytes());
            chunks.push(MarkdownChunk {
                index: chunks.len(),
                heading_path: sec.heading_path,
                heading_id: sec.heading_id,
                markdown: md,
                plain_text: plain,
                char_len,
                content_hash,
                start_byte: acc_start,
                end_byte: acc_end,
            });
        }
    }

    chunks
}

fn prepend_breadcrumb(breadcrumb: Option<&str>, plain: &str) -> String {
    match breadcrumb {
        Some(bc) if !bc.is_empty() && !plain.starts_with(bc) => {
            if plain.is_empty() {
                bc.to_string()
            } else {
                format!("{bc}\n\n{plain}")
            }
        }
        _ => plain.to_string(),
    }
}

struct SourceBlock {
    text: String,
    char_len: usize,
    start_byte: usize,
    end_byte: usize,
}

fn trim_span(src: &str, range_start: usize, range_end: usize) -> (usize, usize) {
    let slice = &src[range_start..range_end];
    let lead = slice.len() - slice.trim_start().len();
    let trail = slice.len() - slice.trim_end().len();
    let start = range_start + lead;
    let end = range_end.saturating_sub(trail);
    if start <= end {
        (start, end)
    } else {
        (range_start, range_start)
    }
}

/// Split a section into fence-safe blocks, and if any single GFM table block exceeds `limit`,
/// split it strictly on row boundaries while repeating the table header + delimiter rows.
fn split_fence_and_table_safe_blocks(
    body: &str,
    body_start_byte: usize,
    limit: usize,
) -> Vec<SourceBlock> {
    let raw_blocks = split_fence_safe_blocks(body, body_start_byte);
    let mut out = Vec::with_capacity(raw_blocks.len());
    for blk in raw_blocks {
        if blk.char_len > limit {
            if let Some(table_parts) = split_large_gfm_table(&blk, limit) {
                out.extend(table_parts);
                continue;
            }
        }
        out.push(blk);
    }
    out
}

fn split_large_gfm_table(block: &SourceBlock, limit: usize) -> Option<Vec<SourceBlock>> {
    struct LineSpan<'a> {
        text: &'a str,
        char_len: usize,
        start_byte: usize,
        end_byte: usize,
    }

    let mut lines = Vec::new();
    let mut offset = block.start_byte;
    for raw_line in block.text.split_inclusive('\n') {
        let no_lf = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let text = no_lf.strip_suffix('\r').unwrap_or(no_lf);
        lines.push(LineSpan {
            text,
            char_len: count_utf8_chars(text.as_bytes()),
            start_byte: offset,
            end_byte: offset + text.len(),
        });
        offset += raw_line.len();
    }

    if lines.len() < 3 || !lines[0].text.contains('|') || !is_table_sep_row(lines[1].text) {
        return None;
    }
    let header_prefix = format!("{}\n{}", lines[0].text, lines[1].text);
    let header_chars = lines[0].char_len + 1 + lines[1].char_len;
    let mut parts = Vec::new();
    let mut cur = header_prefix.clone();
    let mut cur_chars = header_chars;
    let mut has_body_row = false;
    let mut chunk_start = 0usize;
    let mut chunk_end = 0usize;

    for row in &lines[2..] {
        if has_body_row && cur_chars + row.char_len + 1 > limit {
            parts.push(SourceBlock {
                text: cur,
                char_len: cur_chars,
                start_byte: chunk_start,
                end_byte: chunk_end,
            });
            cur = header_prefix.clone();
            cur_chars = header_chars;
            has_body_row = false;
        }
        if !has_body_row {
            chunk_start = row.start_byte;
        }
        chunk_end = row.end_byte;
        cur.push('\n');
        cur.push_str(row.text);
        cur_chars += 1 + row.char_len;
        has_body_row = true;
    }
    if has_body_row {
        parts.push(SourceBlock {
            text: cur,
            char_len: cur_chars,
            start_byte: chunk_start,
            end_byte: chunk_end,
        });
    }
    if parts.len() <= 1 {
        None
    } else {
        Some(parts)
    }
}

fn is_table_sep_row(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty()
        && t.contains('-')
        && t.contains('|')
        && t.bytes()
            .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

fn split_fence_safe_blocks(body: &str, body_start_byte: usize) -> Vec<SourceBlock> {
    let mut blocks = Vec::new();
    let mut block_raw_start = 0usize;
    let mut block_open = false;
    let mut rel_cursor = 0usize;
    let mut in_fence = false;
    let mut fence_char = b'`';
    let mut fence_len = 0usize;

    for raw_line in body.split_inclusive('\n') {
        let lt = raw_line.trim_start();
        let tb = lt.as_bytes();
        if tb.len() >= 3 && (tb[0] == b'`' || tb[0] == b'~') {
            let fc = tb[0];
            let run = tb.iter().take_while(|&&c| c == fc).count();
            if run >= 3 {
                if !in_fence {
                    in_fence = true;
                    fence_char = fc;
                    fence_len = run;
                } else if fc == fence_char && run >= fence_len && lt[run..].trim().is_empty() {
                    in_fence = false;
                }
            }
        }

        if !in_fence && raw_line.trim().is_empty() {
            if block_open {
                let (ts, te) = trim_span(body, block_raw_start, rel_cursor);
                if ts < te {
                    let slice = &body[ts..te];
                    blocks.push(SourceBlock {
                        char_len: count_utf8_chars(slice.as_bytes()),
                        text: slice.to_string(),
                        start_byte: body_start_byte + ts,
                        end_byte: body_start_byte + te,
                    });
                }
                block_open = false;
            }
            rel_cursor += raw_line.len();
            continue;
        }
        if !block_open {
            block_raw_start = rel_cursor;
            block_open = true;
        }
        rel_cursor += raw_line.len();
    }

    if block_open {
        let (ts, te) = trim_span(body, block_raw_start, body.len());
        if ts < te {
            let slice = &body[ts..te];
            blocks.push(SourceBlock {
                char_len: count_utf8_chars(slice.as_bytes()),
                text: slice.to_string(),
                start_byte: body_start_byte + ts,
                end_byte: body_start_byte + te,
            });
        }
    }
    blocks
}

fn parse_atx_heading_line(trimmed_start: &str) -> Option<(u8, &str)> {
    let bytes = trimmed_start.as_bytes();
    let hashes = bytes.iter().take_while(|&&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    if bytes.get(hashes).copied() != Some(b' ') {
        return None;
    }
    let title = trimmed_start[hashes + 1..]
        .trim()
        .trim_end_matches('#')
        .trim();
    if title.is_empty() {
        None
    } else {
        Some((hashes as u8, title))
    }
}

fn heading_level_num(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Strip spoiler delimiters (`||`), resolve `:emoji:`, and omit bare `http(s)://` URLs
/// using SIMD jumps (`scan_any2('|', ':')`) and bulk slice copies.
fn push_clean_plain_segment(writer: &mut PlainWriter, text: &str) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = scan_any2(bytes, b'|', b':', 0);
    if i >= len {
        writer.push_str_collapsed(text);
        return;
    }

    let mut plain_start = 0usize;
    while i < len {
        let b = bytes[i];
        // 1. Strip `||` spoiler delimiters while keeping inner text
        if b == b'|' && i + 1 < len && bytes[i + 1] == b'|' {
            if i > plain_start {
                writer.push_str_collapsed(&text[plain_start..i]);
            }
            i += 2;
            plain_start = i;
            i = scan_any2(bytes, b'|', b':', i);
            continue;
        }

        // 2. Colon triggers: bare `http(s)://` URL (skip for TTS) or `:emoji:` shortcode
        if b == b':' {
            if i + 2 < len && bytes[i + 1] == b'/' && bytes[i + 2] == b'/' {
                let url_start = if i >= 5
                    && i - 5 >= plain_start
                    && bytes[i - 5..i].eq_ignore_ascii_case(b"https")
                    && (i == 5 || bytes[i - 6].is_ascii_whitespace() || bytes[i - 6] == b'(')
                {
                    Some(i - 5)
                } else if i >= 4
                    && i - 4 >= plain_start
                    && bytes[i - 4..i].eq_ignore_ascii_case(b"http")
                    && (i == 4 || bytes[i - 5].is_ascii_whitespace() || bytes[i - 5] == b'(')
                {
                    Some(i - 4)
                } else {
                    None
                };
                if let Some(us) = url_start {
                    if us > plain_start {
                        writer.push_str_collapsed(&text[plain_start..us]);
                    }
                    let mut end = i + 3;
                    while end < len && !bytes[end].is_ascii_whitespace() && bytes[end] != b')' {
                        end += 1;
                    }
                    i = end;
                    plain_start = i;
                    i = scan_any2(bytes, b'|', b':', i);
                    continue;
                }
            }

            if i + 4 < len {
                let max_end = (i + 15).min(len);
                let mut j = i + 1;
                let mut matched = false;
                while j < max_end {
                    if bytes[j] == b':' {
                        if let Some(em) = lookup_shortcode(&text[i + 1..j]) {
                            if i > plain_start {
                                writer.push_str_collapsed(&text[plain_start..i]);
                            }
                            writer.push_non_ws(em);
                            i = j + 1;
                            plain_start = i;
                            matched = true;
                        }
                        break;
                    }
                    if !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-') {
                        break;
                    }
                    j += 1;
                }
                if matched {
                    i = scan_any2(bytes, b'|', b':', i);
                    continue;
                }
            }
        }

        i = scan_any2(bytes, b'|', b':', i + 1);
    }

    if plain_start < len {
        writer.push_str_collapsed(&text[plain_start..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_split_paragraph_chunks_have_distinct_monotonic_utf8_spans() {
        let p1 = "Paragraph one café 🦀 discusses parsing performance with exact byte spans across multi-byte UTF-8 source text without drifting.";
        let p2 = "Paragraph two 日本語 continues with another substantial block of prose designed to exceed the two hundred char limit when paired.";
        let p3 = "Paragraph three naïve finishes the oversized section cleanly with distinct trailing offsets inside the trimmed markdown document.";
        let input = format!("\n  # Section One\n\n{p1}\n\n{p2}\n\n{p3}\n  ");
        let trimmed = input.trim();

        let chunks = chunk_markdown(&input, 200);
        assert!(
            chunks.len() >= 3,
            "expected >=3 sub-split chunks, got {}",
            chunks.len()
        );

        let mut prev_end = 0usize;
        for (i, ch) in chunks.iter().enumerate() {
            assert!(ch.start_byte < ch.end_byte, "chunk {i} empty span");
            assert!(ch.end_byte <= trimmed.len(), "chunk {i} out of bounds");
            if i > 0 {
                assert!(
                    ch.start_byte >= prev_end,
                    "chunk {i} start {} < prev_end {prev_end}",
                    ch.start_byte
                );
                assert!(
                    ch.start_byte > chunks[i - 1].start_byte,
                    "chunk {i} start not strictly increasing"
                );
            }
            assert_eq!(
                &trimmed[ch.start_byte..ch.end_byte],
                ch.markdown,
                "chunk {i} byte span must slice exact markdown"
            );
            prev_end = ch.end_byte;
        }
    }

    #[test]
    fn sub_split_gfm_table_chunks_track_body_row_spans() {
        let mut md = String::from("# Data\n\n| Item | Note |\n| --- | --- |\n");
        for i in 0..16 {
            md.push_str(&format!("| Row {i:02} café | 🦀 value {i:02} |\n"));
        }
        let trimmed = md.trim();
        let chunks = chunk_markdown(&md, 200);
        assert!(
            chunks.len() >= 3,
            "expected >=3 table chunks, got {}",
            chunks.len()
        );

        let mut prev_end = 0usize;
        for (i, ch) in chunks.iter().enumerate() {
            assert!(ch.start_byte < ch.end_byte && ch.end_byte <= trimmed.len());
            if i > 0 {
                assert!(
                    ch.start_byte > prev_end,
                    "table chunk {i} must advance past prev_end"
                );
                let sliced = &trimmed[ch.start_byte..ch.end_byte];
                assert!(
                    !sliced.starts_with("| Item | Note |"),
                    "continuation chunk {i} span must point to body rows, not header"
                );
                assert!(
                    ch.markdown.ends_with(sliced),
                    "continuation chunk {i} must end with its exact source body rows"
                );
            }
            prev_end = ch.end_byte;
        }
    }
}
