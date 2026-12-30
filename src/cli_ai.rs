//! Compact agent-readable (`--ai`) formatting and document inspection for `scribbly-md` CLI.
//! Kept in the binary crate so `libscribbly_md.so` and `wasm32` targets incur zero size overhead.

use std::fmt::Write as _;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::Serialize;

use scribbly_md::{
    extract_frontmatter, extract_plain_text, extract_toc, Frontmatter, MarkdownChunk, TocEntry,
};

pub const DEFAULT_AI_TOP: usize = 25;
pub const DEFAULT_PLAIN_PREVIEW_CHARS: usize = 512;

const FIELD_CAP: usize = 120;
const LINK_TEXT_CAP: usize = 80;
const LINK_URL_CAP: usize = 160;
const HEADING_TEXT_CAP: usize = 120;
const CHUNK_PATH_CAP: usize = 80;
const CHUNK_PREVIEW_CAP: usize = 120;
const SOURCE_CAP: usize = 96;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkEntry {
    pub text: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocInspect {
    pub bytes: usize,
    pub lines: usize,
    pub words: usize,
    pub code_blocks: usize,
    pub frontmatter_format: Option<String>,
    pub frontmatter_fields: Vec<(String, String)>,
    pub headings: Vec<TocEntry>,
    pub links: Vec<LinkEntry>,
}

/// Inspects a Markdown document for metadata, structure, headings, links, and frontmatter fields.
pub fn inspect_markdown(input: &str) -> DocInspect {
    let lines = count_lines(input);
    let plain = extract_plain_text(input);
    let words = plain.split_whitespace().count();
    let fm = extract_frontmatter(input);
    let (frontmatter_format, frontmatter_fields) = match fm {
        Some(f) => {
            let fields = parse_frontmatter_fields(&f.format, &f.raw);
            (Some(f.format), fields)
        }
        None => (None, Vec::new()),
    };
    let headings = extract_toc(input);
    let (links, code_blocks) = extract_links_and_code_blocks(input);

    DocInspect {
        bytes: input.len(),
        lines,
        words,
        code_blocks,
        frontmatter_format,
        frontmatter_fields,
        headings,
        links,
    }
}

fn count_lines(s: &str) -> usize {
    if s.is_empty() {
        0
    } else {
        s.lines().count()
    }
}

fn extract_links_and_code_blocks(input: &str) -> (Vec<LinkEntry>, usize) {
    let trimmed = input.strip_prefix('\u{feff}').unwrap_or(input);
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;

    let mut links = Vec::new();
    let mut code_blocks = 0usize;
    let mut in_meta = false;
    let mut active_link: Option<(String, String)> = None;

    for ev in Parser::new_ext(trimmed, opts) {
        match ev {
            Event::Start(Tag::MetadataBlock(_)) => in_meta = true,
            Event::End(TagEnd::MetadataBlock(_)) => in_meta = false,
            _ if in_meta => {}
            Event::Start(Tag::CodeBlock(_)) => code_blocks += 1,
            Event::Start(Tag::Link { dest_url, .. }) => {
                active_link = Some((String::new(), dest_url.to_string()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((text, url)) = active_link.take() {
                    links.push(LinkEntry { text, url });
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((ref mut text, _)) = active_link {
                    text.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((ref mut text, _)) = active_link {
                    text.push(' ');
                }
            }
            _ => {}
        }
    }

    (links, code_blocks)
}

/// Parses simple YAML (`key: value`, lists, nested keys) or TOML (`key = value`, `[section]`)
/// frontmatter into ordered `(key, value)` pairs without pulling in external parser crates.
pub fn parse_frontmatter_fields(format: &str, raw: &str) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    if format == "toml" {
        let mut section = String::new();
        for line in raw.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if t.starts_with('[') && t.ends_with(']') {
                section = t.trim_matches(['[', ']']).trim().to_string();
                continue;
            }
            if let Some((k, v)) = t.split_once('=') {
                let key_part = k.trim();
                let key = if section.is_empty() {
                    key_part.to_string()
                } else {
                    format!("{section}.{key_part}")
                };
                let val = strip_matching_quotes(v.trim()).to_string();
                fields.push((key, val));
            } else {
                fields.push(("_".to_string(), t.to_string()));
            }
        }
        return fields;
    }

    // YAML-style frontmatter
    let mut current_parent: Option<String> = None;
    for line in raw.lines() {
        let trimmed_end = line.trim_end();
        let trimmed = trimmed_end.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = trimmed_end.len() - trimmed.len();
        if indent > 0 {
            if let Some(item) = trimmed.strip_prefix("- ") {
                let val = strip_matching_quotes(item.trim());
                if let Some(last) = fields.last_mut() {
                    if !last.1.is_empty() {
                        last.1.push_str(", ");
                    }
                    last.1.push_str(val);
                    continue;
                }
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = match &current_parent {
                    Some(parent) => format!("{parent}.{}", k.trim()),
                    None => k.trim().to_string(),
                };
                let val = strip_matching_quotes(v.trim()).to_string();
                fields.push((key, val));
                continue;
            }
            if let Some(last) = fields.last_mut() {
                if !last.1.is_empty() {
                    last.1.push(' ');
                }
                last.1.push_str(trimmed);
                continue;
            }
        }

        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_string();
            let val = strip_matching_quotes(v.trim()).to_string();
            if val.is_empty() {
                current_parent = Some(key.clone());
                fields.push((key, String::new()));
            } else {
                current_parent = None;
                fields.push((key, val));
            }
        } else {
            current_parent = None;
            fields.push(("_".to_string(), trimmed.to_string()));
        }
    }

    // Remove empty placeholder parent entries when nested `parent.child` keys were added.
    let mut cleaned: Vec<(String, String)> = Vec::with_capacity(fields.len());
    for (i, (k, v)) in fields.iter().enumerate() {
        if v.is_empty() {
            let prefix = format!("{k}.");
            if fields[i + 1..]
                .iter()
                .any(|(nk, _)| nk.starts_with(&prefix))
            {
                continue;
            }
        }
        cleaned.push((k.clone(), v.clone()));
    }
    cleaned
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2 {
        let bytes = s.as_bytes();
        if (bytes[0] == b'"' && bytes[s.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[s.len() - 1] == b'\'')
        {
            return &s[1..s.len() - 1];
        }
    }
    s
}

/// Strips ANSI CSI/OSC sequences and collapses `\t`, `\r`, `\n`, and control characters into
/// single ASCII spaces so untrusted values can never spoof TSV columns or inject new lines.
pub fn sanitize_single_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut prev_ctrl_space = false;

    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }

        if ch == '\t' || ch == '\r' || ch == '\n' || ch.is_control() {
            if !prev_ctrl_space {
                out.push(' ');
                prev_ctrl_space = true;
            }
        } else {
            out.push(ch);
            prev_ctrl_space = false;
        }
    }
    out
}

/// Sanitizes `s` to a single line and applies 60/40 middle-truncation (`head~tail`) when its
/// character count exceeds `max_chars` (`0` disables truncation).
pub fn middle_truncate(s: &str, max_chars: usize) -> (String, bool) {
    let clean = sanitize_single_line(s);
    if max_chars == 0 {
        return (clean, false);
    }
    let total = clean.chars().count();
    if total <= max_chars {
        return (clean, false);
    }
    if max_chars == 1 {
        return ("~".to_string(), true);
    }

    let budget = max_chars - 1;
    let head_len = (budget * 6) / 10;
    let tail_len = budget - head_len;
    let skip_len = total - head_len - tail_len;

    let mut out = String::with_capacity(max_chars + 8);
    let mut iter = clean.chars();
    for _ in 0..head_len {
        if let Some(ch) = iter.next() {
            out.push(ch);
        }
    }
    out.push('~');
    for ch in iter.skip(skip_len) {
        out.push(ch);
    }
    (out, true)
}

/// Formats a single-token `@header` scalar value (no whitespace, path-compacted, middle-truncated).
pub fn format_scalar(s: &str, max_chars: usize) -> String {
    let clean = sanitize_single_line(s);
    let compact: String = clean
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect();
    let compacted = compact_path_prefix(&compact, max_chars);
    let (res, _) = middle_truncate(&compacted, max_chars);
    if res.is_empty() {
        "-".to_string()
    } else {
        res
    }
}

fn compact_path_prefix(s: &str, max_chars: usize) -> String {
    if max_chars == 0 || s.chars().count() <= max_chars {
        return s.to_string();
    }
    if s.starts_with('/') {
        if let Some(slash) = s.rfind('/') {
            if slash > 12 && slash + 1 < s.len() {
                return format!(".../{}", &s[slash + 1..]);
            }
        }
    }
    s.to_string()
}

fn effective_limit(total: usize, top: usize) -> usize {
    if top == 0 {
        total
    } else {
        total.min(top)
    }
}

pub fn format_ai_error(cause: &str, hint: Option<&str>) -> String {
    let clean_cause = sanitize_single_line(cause);
    match hint {
        Some(h) => format!(
            "!err scribbly-md: {} [hint: {}]",
            clean_cause.trim(),
            sanitize_single_line(h).trim()
        ),
        None => format!("!err scribbly-md: {}", clean_cause.trim()),
    }
}

pub fn format_inspect_human(doc: &DocInspect, source: &str) -> String {
    let mut out = String::with_capacity(512);
    let fm = doc.frontmatter_format.as_deref().unwrap_or("none");
    let _ = writeln!(out, "source:      {source}");
    let _ = writeln!(out, "bytes:       {}", doc.bytes);
    let _ = writeln!(out, "lines:       {}", doc.lines);
    let _ = writeln!(out, "words:       {}", doc.words);
    let _ = writeln!(out, "headings:    {}", doc.headings.len());
    let _ = writeln!(out, "links:       {}", doc.links.len());
    let _ = writeln!(out, "code_blocks: {}", doc.code_blocks);
    let _ = writeln!(
        out,
        "frontmatter: {fm} ({} fields)",
        doc.frontmatter_fields.len()
    );
    if !doc.headings.is_empty() {
        out.push_str("\nheadings:\n");
        for h in &doc.headings {
            let _ = writeln!(out, "  h{} [{}] {}", h.level, h.id, h.text);
        }
    }
    out
}

pub fn format_inspect_ai(
    doc: &DocInspect,
    source: &str,
    top: usize,
    render_html_bytes: Option<usize>,
) -> String {
    let mut out = String::with_capacity(1024);
    let src = format_scalar(source, SOURCE_CAP);
    let fm = doc.frontmatter_format.as_deref().unwrap_or("none");

    // 1. Summary scalar header
    if let Some(html_bytes) = render_html_bytes {
        let _ = writeln!(
            out,
            "@scribbly-md cmd=render bytes={} html_bytes={} lines={} words={} headings={} links={} code_blocks={} frontmatter={} source={}",
            doc.bytes,
            html_bytes,
            doc.lines,
            doc.words,
            doc.headings.len(),
            doc.links.len(),
            doc.code_blocks,
            fm,
            src
        );
    } else {
        let _ = writeln!(
            out,
            "@scribbly-md bytes={} lines={} words={} headings={} links={} code_blocks={} frontmatter={} source={}",
            doc.bytes,
            doc.lines,
            doc.words,
            doc.headings.len(),
            doc.links.len(),
            doc.code_blocks,
            fm,
            src
        );
    }

    // 2. Frontmatter table (when present)
    if doc.frontmatter_format.is_some() {
        write_frontmatter_section(&mut out, &doc.frontmatter_fields, top, "frontmatter");
    }

    // 3. Headings table
    write_headings_section(&mut out, &doc.headings, top, "toc");

    // 4. Links table
    write_links_section(&mut out, &doc.links, top);

    out
}

pub fn format_toc_ai(input: &str, toc: &[TocEntry], source: &str, top: usize) -> String {
    let mut out = String::with_capacity(512);
    let _ = writeln!(
        out,
        "@scribbly-md cmd=toc bytes={} lines={} headings={} source={}",
        input.len(),
        count_lines(input),
        toc.len(),
        format_scalar(source, SOURCE_CAP)
    );
    write_headings_section(&mut out, toc, top, "toc");
    out
}

pub fn format_frontmatter_ai(
    input: &str,
    fm: Option<&Frontmatter>,
    source: &str,
    top: usize,
) -> String {
    let mut out = String::with_capacity(512);
    let (present, format_label, fields) = match fm {
        Some(f) => (
            true,
            f.format.as_str(),
            parse_frontmatter_fields(&f.format, &f.raw),
        ),
        None => (false, "none", Vec::new()),
    };
    let _ = writeln!(
        out,
        "@scribbly-md cmd=frontmatter present={} format={} bytes={} lines={} fields={} source={}",
        present,
        format_label,
        input.len(),
        count_lines(input),
        fields.len(),
        format_scalar(source, SOURCE_CAP)
    );
    write_frontmatter_section(&mut out, &fields, top, "frontmatter");
    out
}

pub fn format_chunks_ai(
    input: &str,
    chunks: &[MarkdownChunk],
    max_chars: usize,
    source: &str,
    top: usize,
) -> String {
    let mut out = String::with_capacity(1024);
    let total = chunks.len();
    let shown = effective_limit(total, top);
    let _ = writeln!(
        out,
        "@scribbly-md cmd=chunks bytes={} chunks={} max_chars={} source={}",
        input.len(),
        total,
        max_chars,
        format_scalar(source, SOURCE_CAP)
    );
    let _ = writeln!(
        out,
        "#chunks[{shown}/{total}]\tindex\tchars\tbytes\thash\theading_path\tpreview"
    );
    for c in chunks.iter().take(shown) {
        let raw_path = if c.heading_path.is_empty() {
            "-".to_string()
        } else {
            c.heading_path.join(" > ")
        };
        let (path_cell, _) = middle_truncate(&raw_path, CHUNK_PATH_CAP);
        let (preview_cell, _) = middle_truncate(c.plain_text.trim(), CHUNK_PREVIEW_CAP);
        let _ = writeln!(
            out,
            "{}\t{}\t{}..{}\t{}\t{}\t{}",
            c.index, c.char_len, c.start_byte, c.end_byte, c.content_hash, path_cell, preview_cell
        );
    }
    let omitted = total.saturating_sub(shown);
    if omitted > 0 {
        let _ = writeln!(
            out,
            "> omitted={omitted} next=\"scribbly-md chunks --ai --top {total}\""
        );
    }
    out
}

pub fn format_plain_ai(input: &str, plain: &str, source: &str, max_preview: usize) -> String {
    let mut out = String::with_capacity(512);
    let clean = sanitize_single_line(plain.trim());
    let total_chars = clean.chars().count();
    let words = plain.split_whitespace().count();
    let _ = writeln!(
        out,
        "@scribbly-md cmd=plain bytes={} plain_chars={} words={} lines={} source={}",
        input.len(),
        total_chars,
        words,
        count_lines(plain),
        format_scalar(source, SOURCE_CAP)
    );

    if total_chars == 0 || max_preview == 0 {
        let _ = writeln!(out, "#plain[0/{total_chars}]\ttext");
        if total_chars > 0 {
            let _ = writeln!(out, "> omitted={total_chars} next=\"scribbly-md plain\"");
        }
        return out;
    }

    let (preview, truncated) = middle_truncate(&clean, max_preview);
    let shown_chars = preview.chars().count();
    let _ = writeln!(out, "#plain[{shown_chars}/{total_chars}]\ttext");
    let _ = writeln!(out, "{preview}");
    if truncated {
        let omitted = total_chars.saturating_sub(shown_chars).max(1);
        let _ = writeln!(
            out,
            "> omitted={omitted} next=\"scribbly-md plain --ai --max-chars {total_chars}\""
        );
    }
    out
}

pub fn format_normalize_ai(input: &str, normalized: &str, source: &str) -> String {
    let changed = input != normalized;
    format!(
        "@scribbly-md cmd=normalize bytes_in={} bytes_out={} changed={} lines_in={} lines_out={} source={}\n",
        input.len(),
        normalized.len(),
        changed,
        count_lines(input),
        count_lines(normalized),
        format_scalar(source, SOURCE_CAP)
    )
}

fn write_frontmatter_section(
    out: &mut String,
    fields: &[(String, String)],
    top: usize,
    next_cmd: &str,
) {
    let total = fields.len();
    let shown = effective_limit(total, top);
    let _ = writeln!(out, "#frontmatter[{shown}/{total}]\tkey\tvalue");
    for (k, v) in fields.iter().take(shown) {
        let (key_cell, _) = middle_truncate(k, 64);
        let (val_cell, _) = middle_truncate(v, FIELD_CAP);
        let _ = writeln!(out, "{key_cell}\t{val_cell}");
    }
    let omitted = total.saturating_sub(shown);
    if omitted > 0 {
        let _ = writeln!(
            out,
            "> omitted={omitted} next=\"scribbly-md {next_cmd} --ai --top {total}\""
        );
    }
}

fn write_headings_section(out: &mut String, headings: &[TocEntry], top: usize, next_cmd: &str) {
    let total = headings.len();
    let shown = effective_limit(total, top);
    let _ = writeln!(out, "#headings[{shown}/{total}]\tlevel\tid\ttext");
    for h in headings.iter().take(shown) {
        let (id_cell, _) = middle_truncate(&h.id, 64);
        let (text_cell, _) = middle_truncate(&h.text, HEADING_TEXT_CAP);
        let _ = writeln!(out, "{}\t{}\t{}", h.level, id_cell, text_cell);
    }
    let omitted = total.saturating_sub(shown);
    if omitted > 0 {
        let _ = writeln!(
            out,
            "> omitted={omitted} next=\"scribbly-md {next_cmd} --ai --top {total}\""
        );
    }
}

fn write_links_section(out: &mut String, links: &[LinkEntry], top: usize) {
    let total = links.len();
    let shown = effective_limit(total, top);
    let _ = writeln!(out, "#links[{shown}/{total}]\ttext\turl");
    for link in links.iter().take(shown) {
        let (text_cell, _) = middle_truncate(link.text.trim(), LINK_TEXT_CAP);
        let (url_cell, _) = middle_truncate(link.url.trim(), LINK_URL_CAP);
        let _ = writeln!(out, "{text_cell}\t{url_cell}");
    }
    let omitted = total.saturating_sub(shown);
    if omitted > 0 {
        let _ = writeln!(
            out,
            "> omitted={omitted} next=\"scribbly-md inspect --ai --top {total}\""
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scribbly_md::chunk_markdown;

    #[test]
    fn sanitize_strips_ansi_and_collapses_controls() {
        let dirty = "\x1b[31mRed\x1b[0m\tCol2\r\nLine2\x07Bell";
        let clean = sanitize_single_line(dirty);
        assert_eq!(clean, "Red Col2 Line2 Bell");
        assert!(!clean.contains('\t'));
        assert!(!clean.contains('\n'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\x1b'));
    }

    #[test]
    fn middle_truncate_uses_60_40_split() {
        let input = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let (out, truncated) = middle_truncate(input, 21);
        assert!(truncated);
        assert_eq!(out.chars().count(), 21);
        // budget = 20 -> head = 12, tail = 8
        assert_eq!(out, "0123456789ab~STUVWXYZ");

        let (exact, was_trunc) = middle_truncate("short", 21);
        assert!(!was_trunc);
        assert_eq!(exact, "short");
    }

    #[test]
    fn inspect_ai_emits_frontmatter_headings_links_and_omission_receipts() {
        let doc = "---\ntitle: \"Guide\tWith\x07Control\"\ntags:\n  - rust\n  - markdown\n---\n\n\
                   # First Heading\n\n\
                   See [Rust\nLang](https://www.rust-lang.org) and [Docs](https://docs.rs).\n\n\
                   ## Second Heading\n\n\
                   ### Third Heading\n\n\
                   ```rust\nfn main() {}\n```\n";
        let inspected = inspect_markdown(doc);
        assert_eq!(inspected.code_blocks, 1);
        assert_eq!(inspected.headings.len(), 3);
        assert_eq!(inspected.links.len(), 2);

        let ai = format_inspect_ai(&inspected, "docs/guide.md", 1, None);
        assert!(ai.starts_with("@scribbly-md bytes="));
        assert!(
            ai.contains("headings=3 links=2 code_blocks=1 frontmatter=yaml source=docs/guide.md")
        );
        assert!(ai.contains("#frontmatter[1/2]\tkey\tvalue\n"));
        assert!(ai.contains("title\tGuide With Control\n"));
        assert!(ai.contains("> omitted=1 next=\"scribbly-md frontmatter --ai --top 2\"\n"));
        assert!(ai.contains("#headings[1/3]\tlevel\tid\ttext\n"));
        assert!(ai.contains("> omitted=2 next=\"scribbly-md toc --ai --top 3\"\n"));
        assert!(ai.contains("#links[1/2]\ttext\turl\n"));
        assert!(ai.contains("Rust Lang\thttps://www.rust-lang.org\n"));
        assert!(ai.contains("> omitted=1 next=\"scribbly-md inspect --ai --top 2\"\n"));

        // Verify strict single-line TSV column counts on every data row.
        for line in ai.lines() {
            if line.starts_with("1\t") {
                assert_eq!(line.split('\t').count(), 3);
            }
            assert!(!line.contains('\x1b'));
        }
    }

    #[test]
    fn top_zero_shows_all_rows_without_omitted_receipt() {
        let doc = "# One\n## Two\n### Three\n";
        let toc = extract_toc(doc);
        let ai = format_toc_ai(doc, &toc, "stdin", 0);
        assert!(ai.contains("#headings[3/3]\tlevel\tid\ttext\n"));
        assert!(!ai.contains("> omitted="));
    }

    #[test]
    fn chunks_ai_sanitizes_and_reports_omitted() {
        let doc = "# Alpha\n\nFirst paragraph with\ttab.\n\n# Beta\n\nSecond paragraph.\n";
        let chunks = chunk_markdown(doc, 1200);
        let ai = format_chunks_ai(doc, &chunks, 1200, "test.md", 1);
        assert!(ai.starts_with("@scribbly-md cmd=chunks "));
        assert!(ai.contains("#chunks[1/2]\tindex\tchars\tbytes\thash\theading_path\tpreview\n"));
        assert!(ai.contains("> omitted=1 next=\"scribbly-md chunks --ai --top 2\"\n"));
        let data_line = ai.lines().nth(2).expect("chunk row");
        assert_eq!(data_line.split('\t').count(), 6);
    }

    #[test]
    fn frontmatter_ai_handles_absent_and_toml() {
        let none_ai = format_frontmatter_ai("# Plain", None, "stdin", 25);
        assert!(none_ai.contains("present=false format=none"));
        assert!(none_ai.contains("#frontmatter[0/0]\tkey\tvalue\n"));

        let toml_doc = "+++\ntitle = \"Hello\"\n[meta]\nauthor = \"GTFO\"\n+++\n# Body\n";
        let fm = extract_frontmatter(toml_doc);
        let ai = format_frontmatter_ai(toml_doc, fm.as_ref(), "post.md", 25);
        assert!(ai.contains("present=true format=toml"));
        assert!(ai.contains("title\tHello\n"));
        assert!(ai.contains("meta.author\tGTFO\n"));
    }

    #[test]
    fn plain_ai_truncates_and_emits_receipt() {
        let long = "word ".repeat(200);
        let plain = extract_plain_text(&long);
        let ai = format_plain_ai(&long, &plain, "stdin", 40);
        assert!(ai.starts_with("@scribbly-md cmd=plain "));
        assert!(ai.contains("#plain[40/"));
        assert!(ai.contains("~"));
        assert!(ai.contains("> omitted="));
    }

    #[test]
    fn error_format_is_single_line() {
        let err = format_ai_error("failed to read\nfile\tbad", Some("check path"));
        assert_eq!(
            err,
            "!err scribbly-md: failed to read file bad [hint: check path]"
        );
    }
}
