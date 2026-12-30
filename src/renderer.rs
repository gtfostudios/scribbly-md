//! True streaming `pulldown-cmark` renderer producing semantic, theme-safe HTML.
//!
//! Architecture & invariants:
//! - O(paragraph) peak working memory: `EventStream` merges adjacent `Event::Text` slices on the
//!   fly with bounded lookahead; only the active paragraph is buffered when standalone embeds,
//!   local-image figures, or cross-event `||**bold** spoiler||` pairing are active.
//! - Native GFM Alert callouts (`> [!NOTE|TIP|IMPORTANT|WARNING|CAUTION]`) emit exact GitHub
//!   `.markdown-alert-*` `<aside>` blocks in Semantic mode and `.scribbly-callout-*` in Utility mode.
//! - Zero-JS server-side syntax highlighting (`highlight.rs`) on fenced code blocks.
//! - Non-rounded `<table>` wrapped in `<div class="scribbly-table-wrap">` in Utility mode.
//! - All raw HTML events are escaped (`push_escaped_text`); URLs follow a strict allowlist.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write as IoWrite};

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, CowStr, Event, HeadingLevel, LinkType, Options,
    Parser, Tag, TagEnd,
};

use crate::embeds::{extract_x_status, extract_youtube_id, push_x_embed, push_youtube_embed};
use crate::escape::{
    is_allowed_image_host, is_external_http_url, is_safe_local_image_url, is_safe_url,
    push_escaped, push_escaped_href, push_escaped_text, strip_dangerous_unicode,
};
use crate::extract::slugify_heading;
use crate::highlight::push_highlighted;
use crate::inline::{push_inline_text, spoiler_close_tag, DocInlineHints};
use crate::simd::{find_subslice, scan_byte};
use crate::{OutputStyle, RenderOptions};

const SVG_COPY: &str = "<svg class=\"scribbly-copy-icon\" aria-hidden=\"true\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.5\"><rect x=\"9\" y=\"9\" width=\"13\" height=\"13\" rx=\"2\" ry=\"2\"/><path d=\"M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1\"/></svg>";
const SVG_CHECK_COPY: &str = "<svg class=\"scribbly-check-icon\" aria-hidden=\"true\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"3\"><polyline points=\"20 6 9 17 4 12\"/></svg>";

#[inline]
fn push_u64(out: &mut String, mut n: u64) {
    let mut buf = [0u8; 20];
    let mut pos = 20usize;
    loop {
        pos -= 1;
        buf[pos] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if let Ok(s) = std::str::from_utf8(&buf[pos..]) {
        out.push_str(s);
    }
}

#[derive(Debug, Default)]
struct ActiveImage {
    active: bool,
    url: String,
    alt: String,
    title: String,
    is_local_image: bool,
}

#[derive(Debug)]
struct TableState {
    alignments: Vec<Alignment>,
    in_head: bool,
    tbody_open: bool,
    col_idx: usize,
}

#[derive(Debug, Default)]
struct CodeBlockState {
    active: bool,
    lang: String,
    code: String,
}

#[derive(Debug)]
enum ListKind {
    Unordered,
    Ordered,
}

#[derive(Debug)]
struct ListItemState {
    is_task: bool,
    opened: bool,
    suppress_first_para: bool,
    in_suppressed_para: bool,
}

/// Streaming iterator adapter with tiny bounded lookahead (for `TaskListMarker` peeking)
/// and on-demand `Event::Text` coalescing (zero-alloc on the direct streaming fast path).
struct EventStream<'a> {
    parser: Parser<'a>,
    pending: Option<Event<'a>>,
    lookahead: VecDeque<Event<'a>>,
    eof: bool,
}

impl<'a> EventStream<'a> {
    fn new(parser: Parser<'a>) -> Self {
        Self {
            parser,
            pending: None,
            lookahead: VecDeque::with_capacity(4),
            eof: false,
        }
    }

    #[inline]
    fn pull_raw(&mut self) -> Option<Event<'a>> {
        if let Some(ev) = self.pending.take() {
            return Some(ev);
        }
        if self.eof {
            return None;
        }
        match self.parser.next() {
            Some(ev) => Some(ev),
            None => {
                self.eof = true;
                None
            }
        }
    }

    #[inline]
    fn next_raw(&mut self) -> Option<Event<'a>> {
        if let Some(ev) = self.lookahead.pop_front() {
            return Some(ev);
        }
        self.pull_raw()
    }

    /// Consume the next event only if it is `Event::Text`, otherwise keep it queued.
    #[inline]
    fn take_if_text(&mut self) -> Option<CowStr<'a>> {
        if let Some(front) = self.lookahead.front() {
            if matches!(front, Event::Text(_)) {
                if let Some(Event::Text(t)) = self.lookahead.pop_front() {
                    return Some(t);
                }
            }
            return None;
        }
        match self.pull_raw() {
            Some(Event::Text(t)) => Some(t),
            Some(other) => {
                self.pending = Some(other);
                None
            }
            None => None,
        }
    }

    /// Pull next event with adjacent `Event::Text` merged into one `Event::Text` (used only when
    /// buffering a paragraph or heading).
    fn next_coalesced(&mut self) -> Option<Event<'a>> {
        let first = self.next_raw()?;
        if let Event::Text(mut text) = first {
            let mut merged: Option<String> = None;
            while let Some(next_t) = self.take_if_text() {
                let buf = merged.get_or_insert_with(|| {
                    let mut s = String::with_capacity(text.len() + next_t.len());
                    s.push_str(&text);
                    s
                });
                buf.push_str(&next_t);
            }
            if let Some(buf) = merged {
                text = CowStr::Boxed(buf.into_boxed_str());
            }
            Some(Event::Text(text))
        } else {
            Some(first)
        }
    }

    fn ensure_lookahead(&mut self, count: usize) {
        while self.lookahead.len() < count {
            if let Some(ev) = self.pull_raw() {
                self.lookahead.push_back(ev);
            } else {
                break;
            }
        }
    }

    fn peek(&mut self, idx: usize) -> Option<&Event<'a>> {
        self.ensure_lookahead(idx + 1);
        self.lookahead.get(idx)
    }
}

pub fn render(input: &str, opts: &RenderOptions) -> String {
    if input.is_empty() {
        return String::new();
    }
    // Pre-allocate to avoid repeated reallocations (~1.35x for semantic, ~1.6x for utility).
    let cap = if opts.output_style == OutputStyle::Semantic {
        input.len() + (input.len() >> 2) + 256
    } else {
        input.len() + (input.len() >> 1) + 256
    };
    let mut out = String::with_capacity(cap);
    render_internal(input, opts, &mut out, None::<&mut io::Sink>).expect("infallible String write");
    out
}

/// Stream rendered HTML directly into any `std::io::Write` sink using a bounded 64 KiB
/// scratch buffer (flushing every 32 KiB between top-level blocks). Ideal for large files
/// and CLI pipelines where holding the full HTML output string in RAM is unnecessary.
pub fn render_to_writer<W: IoWrite>(
    input: &str,
    opts: &RenderOptions,
    writer: &mut W,
) -> io::Result<()> {
    if input.is_empty() {
        return Ok(());
    }
    let mut chunk_buf = String::with_capacity(65_536);
    render_internal(input, opts, &mut chunk_buf, Some(writer))?;
    if !chunk_buf.is_empty() {
        writer.write_all(chunk_buf.as_bytes())?;
    }
    Ok(())
}

fn render_internal<W: IoWrite>(
    input: &str,
    opts: &RenderOptions,
    out: &mut String,
    mut sink: Option<&mut W>,
) -> io::Result<()> {
    // Strip invisible Unicode Tag smuggling (U+E0000..=U+E007F) and Bidi overrides (zero-alloc on ASCII).
    let clean_unicode = strip_dangerous_unicode(input);
    // Normalize unescaped `|` inside backtick code spans on GFM table rows so AI-generated
    // tables like `| `MID | FWD` |` never split mid-code-span. Zero allocation fast path when unused.
    let normalized = normalize_table_code_pipes(clean_unicode.as_ref());
    let src = normalized.as_deref().unwrap_or(clean_unicode.as_ref());

    let mut cmark_opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    if opts.smart_punctuation {
        cmark_opts |= Options::ENABLE_SMART_PUNCTUATION;
    }
    if opts.frontmatter {
        cmark_opts |= Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
            | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
    }
    if opts.math {
        cmark_opts |= Options::ENABLE_MATH;
    }
    if opts.definition_lists {
        cmark_opts |= Options::ENABLE_DEFINITION_LIST;
    }
    if opts.sub_sup {
        cmark_opts |= Options::ENABLE_SUBSCRIPT | Options::ENABLE_SUPERSCRIPT;
    }

    // Document-level SIMD pre-scan: prove which inline features are absent across the whole doc
    // so we skip per-paragraph buffering and redundant trigger scans on the common fast path.
    let hints = DocInlineHints::scan(src, opts);
    let any_inline_ext =
        hints.has_spoilers || hints.has_colon || hints.has_mentions || hints.has_wikilinks;
    let may_standalone_para =
        opts.auto_embeds || (opts.allow_local_images && opts.output_style != OutputStyle::Semantic);

    let mut stream = EventStream::new(Parser::new_ext(src, cmark_opts));
    let mut para_buf: Vec<Event<'_>> = Vec::new();
    let mut heading_buf: Vec<Event<'_>> = Vec::new();
    let mut plain_heading = String::with_capacity(64);
    let mut text_scratch = String::new();

    let mut state = RendererState {
        out,
        opts,
        hints,
        code_block_idx: 0,
        code_block: CodeBlockState::default(),
        in_metadata: false,
        link_stack: Vec::new(),
        active_image: ActiveImage::default(),
        table_stack: Vec::new(),
        list_stack: Vec::new(),
        item_stack: Vec::new(),
        blockquote_stack: Vec::new(),
        seen_heading_slugs: HashMap::new(),
        spoiler_open: false,
    };

    // Stream document with O(1) working memory on the common fast path (O(paragraph) only when
    // spoilers or standalone embeds require paragraph lookahead).
    while let Some(ev) = stream.next_raw() {
        // Flush bounded output buffer to streaming sink when >= 32 KiB
        if let Some(ref mut w) = sink {
            if state.out.len() >= 32_768 {
                w.write_all(state.out.as_bytes())?;
                state.out.clear();
            }
        }

        // Fast-path direct Event::Text coalescing into reusable `text_scratch` (0 heap allocs)
        if !state.in_metadata && !state.code_block.active && !state.active_image.active {
            if let Event::Text(first) = ev {
                if !any_inline_ext {
                    push_escaped_text(state.out, &first);
                } else if let Some(second) = stream.take_if_text() {
                    text_scratch.clear();
                    text_scratch.push_str(&first);
                    text_scratch.push_str(&second);
                    while let Some(more) = stream.take_if_text() {
                        text_scratch.push_str(&more);
                    }
                    let in_link = !state.link_stack.is_empty();
                    push_inline_text(
                        state.out,
                        &text_scratch,
                        state.opts,
                        state.hints,
                        in_link,
                        &mut state.spoiler_open,
                        false,
                    );
                } else {
                    let in_link = !state.link_stack.is_empty();
                    push_inline_text(
                        state.out,
                        &first,
                        state.opts,
                        state.hints,
                        in_link,
                        &mut state.spoiler_open,
                        false,
                    );
                }
                continue;
            }
        }

        // 0. Buffer a single Heading (reusing `heading_buf` and `plain_heading`) to emit
        //    deterministic `id="..."` anchor slugs matching `extract_toc()`.
        if !state.code_block.active && !state.in_metadata {
            if let Event::Start(Tag::Heading { level, .. }) = ev {
                if state.opts.heading_ids {
                    heading_buf.clear();
                    plain_heading.clear();
                    while let Some(inner_ev) = if any_inline_ext {
                        stream.next_coalesced()
                    } else {
                        stream.next_raw()
                    } {
                        if matches!(inner_ev, Event::End(TagEnd::Heading(_))) {
                            break;
                        }
                        match &inner_ev {
                            Event::Text(t) | Event::Code(t) => plain_heading.push_str(t),
                            Event::SoftBreak | Event::HardBreak => plain_heading.push(' '),
                            _ => {}
                        }
                        heading_buf.push(inner_ev);
                    }

                    let trimmed_heading = plain_heading.trim();
                    let slug = if !trimmed_heading.is_empty() {
                        Some(slugify_heading(
                            trimmed_heading,
                            &mut state.seen_heading_slugs,
                        ))
                    } else {
                        None
                    };
                    state.open_heading(level, slug.as_deref());
                    state.render_inline_slice(&heading_buf);
                    state.end_tag(&TagEnd::Heading(level));
                    continue;
                }
            }
        }

        // 1. Buffer a single Paragraph ONLY when needed for:
        //    - Standalone YouTube/X/local-image paragraphs (top-level only)
        //    - Cross-event `||**bold** spoiler||` pairing (only when doc contains `||`)
        if !state.code_block.active
            && !state.in_metadata
            && matches!(ev, Event::Start(Tag::Paragraph))
        {
            let can_standalone = may_standalone_para
                && state.table_stack.is_empty()
                && state.item_stack.is_empty()
                && state.blockquote_stack.is_empty();
            if can_standalone || state.hints.has_spoilers {
                para_buf.clear();
                let mut depth = 1usize;
                while let Some(inner_ev) = stream.next_coalesced() {
                    match &inner_ev {
                        Event::Start(Tag::Paragraph) => depth += 1,
                        Event::End(TagEnd::Paragraph) => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    para_buf.push(inner_ev);
                }

                if can_standalone && state.try_render_standalone_paragraph(&para_buf) {
                    continue;
                }

                state.start_tag(&Tag::Paragraph);
                state.render_inline_slice(&para_buf);
                state.close_dangling_spoiler();
                state.end_tag(&TagEnd::Paragraph);
                continue;
            }
        }

        // 2. Peek 1–2 events after Start(Tag::Item) for GFM TaskListMarker
        if !state.code_block.active && !state.in_metadata && matches!(ev, Event::Start(Tag::Item)) {
            let task_info = match stream.peek(0) {
                Some(Event::TaskListMarker(checked)) => Some((*checked, 0usize)),
                Some(Event::Start(Tag::Paragraph)) => match stream.peek(1) {
                    Some(Event::TaskListMarker(checked)) => Some((*checked, 1usize)),
                    _ => None,
                },
                _ => None,
            };

            if let Some((checked, pos)) = task_info {
                state.open_list_item(true, checked);
                // Remove the consumed TaskListMarker from the tiny lookahead queue
                stream.lookahead.remove(pos);
            } else {
                state.open_list_item(false, false);
            }
            continue;
        }

        state.process_event(&ev, false);
    }

    state.close_dangling_spoiler();
    Ok(())
}

struct RendererState<'a> {
    out: &'a mut String,
    opts: &'a RenderOptions,
    hints: DocInlineHints,
    code_block_idx: usize,
    code_block: CodeBlockState,
    in_metadata: bool,
    link_stack: Vec<bool>, // true = opened <a>, false = unsafe link suppressed
    active_image: ActiveImage,
    table_stack: Vec<TableState>,
    list_stack: Vec<ListKind>,
    item_stack: Vec<ListItemState>,
    blockquote_stack: Vec<bool>, // true = GFM callout (<aside>), false = standard <blockquote>
    seen_heading_slugs: HashMap<String, usize>,
    spoiler_open: bool,
}

impl<'a> RendererState<'a> {
    #[inline]
    fn is_semantic(&self) -> bool {
        self.opts.output_style == OutputStyle::Semantic
    }

    fn open_heading(&mut self, level: HeadingLevel, id: Option<&str>) {
        let (tag_name, cls) = match level {
            HeadingLevel::H1 => ("h1", "scribbly-h1"),
            HeadingLevel::H2 => ("h2", "scribbly-h2"),
            HeadingLevel::H3 => ("h3", "scribbly-h3"),
            HeadingLevel::H4 => ("h4", "scribbly-h4"),
            HeadingLevel::H5 => ("h5", "scribbly-h5"),
            HeadingLevel::H6 => ("h6", "scribbly-h6"),
        };
        self.out.push('<');
        self.out.push_str(tag_name);
        if let Some(slug) = id {
            self.out.push_str(" id=\"");
            push_escaped(self.out, slug);
            self.out.push('"');
        }
        self.opts
            .push_class_attr(self.out, tag_name, None, Some(cls));
        self.out.push('>');
    }
    /// Render a buffered inline event slice (such as a paragraph) with cross-event `||spoiler||` awareness.
    /// Pre-computes the last event containing `||` in one reverse pass so complexity stays strictly O(n).
    fn render_inline_slice(&mut self, slice: &[Event<'_>]) {
        let last_spoiler_ev_idx = if self.hints.has_spoilers {
            slice.iter().rposition(|ev| match ev {
                Event::Text(t) => find_subslice(t.as_bytes(), b"||").is_some(),
                _ => false,
            })
        } else {
            None
        };
        for (i, ev) in slice.iter().enumerate() {
            let has_later_delim =
                matches!(ev, Event::Text(_)) && last_spoiler_ev_idx.is_some_and(|last| last > i);
            self.process_event(ev, has_later_delim);
        }
    }

    #[inline]
    fn close_dangling_spoiler(&mut self) {
        if self.spoiler_open {
            self.out.push_str(spoiler_close_tag(self.opts.output_style));
            self.spoiler_open = false;
        }
    }

    fn try_render_standalone_paragraph(&mut self, inner: &[Event<'_>]) -> bool {
        if inner.is_empty() {
            return false;
        }

        // Case 1: Single bare URL text -> YouTube or X/Twitter embed
        if self.opts.auto_embeds && inner.len() == 1 {
            if let Event::Text(txt) = &inner[0] {
                let trimmed = txt.trim();
                if let Some(vid) = extract_youtube_id(trimmed) {
                    push_youtube_embed(self.out, vid, None, self.opts);
                    return true;
                }
                if let Some((handle, tweet_id)) = extract_x_status(trimmed) {
                    push_x_embed(self.out, handle, tweet_id, self.opts);
                    return true;
                }
            }
        }

        // Case 2: Standalone Markdown link `[title](youtube-url)` -> YouTube embed
        if self.opts.auto_embeds && inner.len() >= 2 {
            if let (Event::Start(Tag::Link { dest_url, .. }), Event::End(TagEnd::Link)) =
                (&inner[0], &inner[inner.len() - 1])
            {
                if inner[1..inner.len() - 1]
                    .iter()
                    .all(|e| matches!(e, Event::Text(_)))
                {
                    if let Some(vid) = extract_youtube_id(dest_url) {
                        let mut label = String::new();
                        for e in &inner[1..inner.len() - 1] {
                            if let Event::Text(t) = e {
                                label.push_str(t);
                            }
                        }
                        push_youtube_embed(self.out, vid, Some(&label), self.opts);
                        return true;
                    }
                }
            }
        }

        // Case 3: Standalone local image figure in Utility mode (e.g. `![alt](/uploads/pic.png "title")`)
        if self.opts.allow_local_images && !self.is_semantic() && inner.len() >= 2 {
            if let (
                Event::Start(Tag::Image {
                    dest_url, title, ..
                }),
                Event::End(TagEnd::Image),
            ) = (&inner[0], &inner[inner.len() - 1])
            {
                if is_safe_local_image_url(dest_url, &self.opts.local_image_prefixes)
                    && inner[1..inner.len() - 1]
                        .iter()
                        .all(|e| matches!(e, Event::Text(_) | Event::Code(_)))
                {
                    let mut alt = String::new();
                    for e in &inner[1..inner.len() - 1] {
                        match e {
                            Event::Text(t) | Event::Code(t) => alt.push_str(t),
                            _ => {}
                        }
                    }
                    self.push_local_image_figure(dest_url.trim(), &alt, title);
                    return true;
                }
            }
        }

        false
    }

    fn open_list_item(&mut self, is_task: bool, checked: bool) {
        if self.is_semantic() {
            if is_task {
                self.out.push_str("<li");
                self.opts
                    .push_class_attr(self.out, "task_item", Some("task-list-item"), None);
                if checked {
                    self.out
                        .push_str("><input type=\"checkbox\" checked disabled> ");
                } else {
                    self.out.push_str("><input type=\"checkbox\" disabled> ");
                }
                self.item_stack.push(ListItemState {
                    is_task: true,
                    opened: true,
                    suppress_first_para: true,
                    in_suppressed_para: false,
                });
            } else {
                self.out.push_str("<li");
                self.opts.push_class_attr(self.out, "list_item", None, None);
                self.out.push('>');
                self.item_stack.push(ListItemState {
                    is_task: false,
                    opened: true,
                    suppress_first_para: false,
                    in_suppressed_para: false,
                });
            }
            return;
        }
        if is_task {
            let def_cls = if checked {
                "scribbly-task-item scribbly-task-checked"
            } else {
                "scribbly-task-item"
            };
            self.out.push_str("<li");
            self.opts
                .push_class_attr(self.out, "task_item", None, Some(def_cls));
            if checked {
                self.out.push_str(
                    "><span class=\"scribbly-task-box\" aria-hidden=\"true\">&#10003;</span><span class=\"scribbly-task-text\">",
                );
            } else {
                self.out.push_str(
                    "><span class=\"scribbly-task-box\" aria-hidden=\"true\"></span><span class=\"scribbly-task-text\">",
                );
            }
            self.item_stack.push(ListItemState {
                is_task: true,
                opened: true,
                suppress_first_para: true,
                in_suppressed_para: false,
            });
        } else {
            self.out.push_str("<li");
            self.opts
                .push_class_attr(self.out, "list_item", None, Some("scribbly-list-item"));
            self.out.push('>');
            self.item_stack.push(ListItemState {
                is_task: false,
                opened: true,
                suppress_first_para: false,
                in_suppressed_para: false,
            });
        }
    }

    fn process_event(&mut self, event: &Event<'_>, has_later_spoiler_delim: bool) {
        // Inside YAML/TOML frontmatter metadata block: omit from rendered HTML
        if self.in_metadata {
            if matches!(event, Event::End(TagEnd::MetadataBlock(_))) {
                self.in_metadata = false;
            }
            return;
        }

        // Inside fenced/indented code block: accumulate raw code bytes verbatim into reusable buffer
        if self.code_block.active {
            match event {
                Event::Text(t) => self.code_block.code.push_str(t),
                Event::End(TagEnd::CodeBlock) => {
                    self.code_block.active = false;
                    self.emit_code_block();
                }
                _ => {}
            }
            return;
        }

        // Inside an active image: collect alt text until End(Image) into reusable buffer
        if self.active_image.active {
            match event {
                Event::Text(t) | Event::Code(t) => self.active_image.alt.push_str(t),
                Event::SoftBreak | Event::HardBreak => self.active_image.alt.push(' '),
                Event::End(TagEnd::Image) => {
                    self.active_image.active = false;
                    self.emit_image();
                }
                _ => {}
            }
            return;
        }

        match event {
            Event::Start(tag) => self.start_tag(tag),
            Event::End(tag_end) => self.end_tag(tag_end),
            Event::Text(txt) => {
                let in_link = !self.link_stack.is_empty();
                push_inline_text(
                    self.out,
                    txt,
                    self.opts,
                    self.hints,
                    in_link,
                    &mut self.spoiler_open,
                    has_later_spoiler_delim,
                );
            }
            Event::Code(code) => {
                self.out.push_str("<code");
                self.opts.push_class_attr(
                    self.out,
                    "code_inline",
                    None,
                    Some("scribbly-inline-code"),
                );
                self.out.push('>');
                push_escaped_text(self.out, code);
                self.out.push_str("</code>");
            }
            Event::Html(raw) | Event::InlineHtml(raw) => {
                // Security invariant: never pass raw HTML tags through from user Markdown.
                push_escaped_text(self.out, raw);
            }
            Event::SoftBreak => {
                if self.opts.soft_breaks {
                    self.out.push_str("<br>\n");
                } else {
                    self.out.push('\n');
                }
            }
            Event::HardBreak => {
                self.out.push_str("<br>\n");
            }
            Event::Rule => {
                self.out.push_str("<hr");
                self.opts
                    .push_class_attr(self.out, "hr", None, Some("scribbly-hr"));
                self.out.push_str(">\n");
            }
            Event::TaskListMarker(checked) => {
                if *checked {
                    self.out.push_str("&#9745; ");
                } else {
                    self.out.push_str("&#9744; ");
                }
            }
            Event::FootnoteReference(name) => {
                self.out.push_str("<sup");
                self.opts.push_class_attr(
                    self.out,
                    "footnote_ref",
                    Some("footnote-ref"),
                    Some("scribbly-footnote-ref"),
                );
                self.out.push_str(">[");
                push_escaped_text(self.out, name);
                self.out.push_str("]</sup>");
            }
            Event::InlineMath(m) => {
                self.out.push_str("<span class=\"math math-inline\">");
                push_escaped_text(self.out, m);
                self.out.push_str("</span>");
            }
            Event::DisplayMath(m) => {
                self.out.push_str("<div class=\"math math-display\">");
                push_escaped_text(self.out, m);
                self.out.push_str("</div>\n");
            }
        }
    }

    fn start_tag(&mut self, tag: &Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                if let Some(item) = self.item_stack.last_mut() {
                    if item.is_task && item.suppress_first_para {
                        item.suppress_first_para = false;
                        item.in_suppressed_para = true;
                        return;
                    }
                }
                self.out.push_str("<p");
                self.opts.push_class_attr(self.out, "p", None, None);
                self.out.push('>');
            }
            Tag::Heading { level, .. } => {
                self.open_heading(*level, None);
            }
            Tag::BlockQuote(kind) => {
                if let Some(alert_kind) = kind {
                    let (variant_slot, sem_cls, util_cls, label) = match alert_kind {
                        BlockQuoteKind::Note => (
                            "callout_note",
                            "markdown-alert markdown-alert-note",
                            "scribbly-callout scribbly-callout-note",
                            "Note",
                        ),
                        BlockQuoteKind::Tip => (
                            "callout_tip",
                            "markdown-alert markdown-alert-tip",
                            "scribbly-callout scribbly-callout-tip",
                            "Tip",
                        ),
                        BlockQuoteKind::Important => (
                            "callout_important",
                            "markdown-alert markdown-alert-important",
                            "scribbly-callout scribbly-callout-important",
                            "Important",
                        ),
                        BlockQuoteKind::Warning => (
                            "callout_warning",
                            "markdown-alert markdown-alert-warning",
                            "scribbly-callout scribbly-callout-warning",
                            "Warning",
                        ),
                        BlockQuoteKind::Caution => (
                            "callout_caution",
                            "markdown-alert markdown-alert-caution",
                            "scribbly-callout scribbly-callout-caution",
                            "Caution",
                        ),
                    };
                    self.blockquote_stack.push(true);
                    self.out.push_str("<aside");
                    if let Some(custom) = self
                        .opts
                        .class_override(variant_slot)
                        .or_else(|| self.opts.class_override("callout"))
                    {
                        if !custom.is_empty() {
                            self.out.push_str(" class=\"");
                            push_escaped(self.out, custom);
                            self.out.push('"');
                        }
                    } else {
                        self.out.push_str(" class=\"");
                        self.out.push_str(if self.is_semantic() {
                            sem_cls
                        } else {
                            util_cls
                        });
                        self.out.push('"');
                    }
                    if self.is_semantic() {
                        self.out.push_str("><p");
                        self.opts.push_class_attr(
                            self.out,
                            "callout_title",
                            Some("markdown-alert-title"),
                            None,
                        );
                        self.out.push('>');
                        self.out.push_str(label);
                        self.out.push_str("</p>");
                    } else {
                        self.out.push_str("><div");
                        self.opts.push_class_attr(
                            self.out,
                            "callout_title",
                            None,
                            Some("scribbly-callout-title"),
                        );
                        self.out.push('>');
                        self.out.push_str(label);
                        self.out.push_str("</div><div");
                        self.opts.push_class_attr(
                            self.out,
                            "callout_body",
                            None,
                            Some("scribbly-callout-body"),
                        );
                        self.out.push('>');
                    }
                } else {
                    self.blockquote_stack.push(false);
                    self.out.push_str("<blockquote");
                    self.opts.push_class_attr(
                        self.out,
                        "blockquote",
                        None,
                        Some("scribbly-blockquote"),
                    );
                    self.out.push_str(">\n");
                }
            }
            Tag::CodeBlock(kind) => {
                self.code_block.lang.clear();
                self.code_block.code.clear();
                if let CodeBlockKind::Fenced(info) = kind {
                    if let Some(lang) = info.split_whitespace().next() {
                        self.code_block.lang.push_str(lang);
                    }
                }
                self.code_block.active = true;
            }
            Tag::List(start_num) => match start_num {
                None => {
                    self.list_stack.push(ListKind::Unordered);
                    self.out.push_str("<ul");
                    self.opts.push_class_attr(
                        self.out,
                        "list_ul",
                        None,
                        Some("scribbly-list scribbly-list-ul"),
                    );
                    self.out.push_str(">\n");
                }
                Some(1) => {
                    self.list_stack.push(ListKind::Ordered);
                    self.out.push_str("<ol");
                    self.opts.push_class_attr(
                        self.out,
                        "list_ol",
                        None,
                        Some("scribbly-list scribbly-list-ol"),
                    );
                    self.out.push_str(">\n");
                }
                Some(n) => {
                    self.list_stack.push(ListKind::Ordered);
                    self.out.push_str("<ol start=\"");
                    push_u64(self.out, *n);
                    self.out.push('"');
                    self.opts.push_class_attr(
                        self.out,
                        "list_ol",
                        None,
                        Some("scribbly-list scribbly-list-ol"),
                    );
                    self.out.push_str(">\n");
                }
            },
            Tag::Item => {
                self.open_list_item(false, false);
            }
            Tag::Emphasis => {
                self.out.push_str("<em");
                self.opts
                    .push_class_attr(self.out, "em", None, Some("scribbly-em"));
                self.out.push('>');
            }
            Tag::Strong => {
                self.out.push_str("<strong");
                self.opts
                    .push_class_attr(self.out, "strong", None, Some("scribbly-strong"));
                self.out.push('>');
            }
            Tag::Strikethrough => {
                self.out.push_str("<del");
                self.opts
                    .push_class_attr(self.out, "del", None, Some("scribbly-del"));
                self.out.push('>');
            }
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => {
                let raw_url = dest_url.trim();

                // `pulldown-cmark` omits `mailto:` on `LinkType::Email` autolinks.
                let mailto_buf;
                let effective_url = if *link_type == LinkType::Email
                    && !raw_url.is_empty()
                    && (raw_url.len() < 7
                        || !raw_url.as_bytes()[..7].eq_ignore_ascii_case(b"mailto:"))
                {
                    mailto_buf = format!("mailto:{raw_url}");
                    mailto_buf.as_str()
                } else {
                    raw_url
                };

                if is_safe_url(effective_url) {
                    self.out.push_str("<a href=\"");
                    push_escaped_href(self.out, effective_url);
                    self.out.push('"');
                    self.opts
                        .push_class_attr(self.out, "link", None, Some("scribbly-link"));
                    if is_external_http_url(effective_url) {
                        self.out
                            .push_str(" target=\"_blank\" rel=\"noopener noreferrer\"");
                    }
                    if !title.is_empty() {
                        self.out.push_str(" title=\"");
                        push_escaped(self.out, title);
                        self.out.push('"');
                    }
                    self.out.push('>');
                    self.link_stack.push(true);
                } else {
                    self.link_stack.push(false);
                }
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                let raw_url = dest_url.trim();
                self.active_image.url.clear();
                self.active_image.url.push_str(raw_url);
                self.active_image.alt.clear();
                self.active_image.title.clear();
                self.active_image.title.push_str(title);
                self.active_image.is_local_image = self.opts.allow_local_images
                    && is_safe_local_image_url(raw_url, &self.opts.local_image_prefixes);
                self.active_image.active = true;
            }
            Tag::Table(alignments) => {
                if self.is_semantic() {
                    self.out.push_str("<table");
                    self.opts.push_class_attr(self.out, "table", None, None);
                    self.out.push_str(">\n");
                } else {
                    self.out.push_str("<div");
                    self.opts.push_class_attr(
                        self.out,
                        "table_wrap",
                        None,
                        Some("scribbly-table-wrap"),
                    );
                    self.out.push_str("><table");
                    self.opts
                        .push_class_attr(self.out, "table", None, Some("scribbly-table"));
                    self.out.push('>');
                }
                self.table_stack.push(TableState {
                    alignments: alignments.clone(),
                    in_head: false,
                    tbody_open: false,
                    col_idx: 0,
                });
            }
            Tag::TableHead => {
                if let Some(ts) = self.table_stack.last_mut() {
                    ts.in_head = true;
                    ts.col_idx = 0;
                }
                self.out.push_str("<thead><tr");
                self.opts
                    .push_class_attr(self.out, "thead_row", None, Some("scribbly-thead-row"));
                self.out.push('>');
            }
            Tag::TableRow => {
                if let Some(ts) = self.table_stack.last_mut() {
                    if !ts.tbody_open {
                        self.out.push_str("<tbody>");
                        ts.tbody_open = true;
                    }
                    ts.col_idx = 0;
                }
                self.out.push_str("<tr");
                self.opts
                    .push_class_attr(self.out, "tr", None, Some("scribbly-tr"));
                self.out.push('>');
            }
            Tag::TableCell => {
                let (in_head, align) = if let Some(ts) = self.table_stack.last_mut() {
                    let a = ts
                        .alignments
                        .get(ts.col_idx)
                        .copied()
                        .unwrap_or(Alignment::None);
                    ts.col_idx += 1;
                    (ts.in_head, a)
                } else {
                    (false, Alignment::None)
                };

                if self.is_semantic() {
                    let (tag, slot) = if in_head {
                        ("<th", "th")
                    } else {
                        ("<td", "td")
                    };
                    self.out.push_str(tag);
                    self.opts.push_class_attr(self.out, slot, None, None);
                    match align {
                        Alignment::Left => self.out.push_str(" align=\"left\">"),
                        Alignment::Center => self.out.push_str(" align=\"center\">"),
                        Alignment::Right => self.out.push_str(" align=\"right\">"),
                        Alignment::None => self.out.push('>'),
                    }
                } else {
                    let (tag, slot, default_cls) = if in_head {
                        (
                            "<th",
                            "th",
                            match align {
                                Alignment::Center => "scribbly-th scribbly-align-center",
                                Alignment::Right => "scribbly-th scribbly-align-right",
                                Alignment::Left | Alignment::None => {
                                    "scribbly-th scribbly-align-left"
                                }
                            },
                        )
                    } else {
                        (
                            "<td",
                            "td",
                            match align {
                                Alignment::Center => "scribbly-td scribbly-align-center",
                                Alignment::Right => "scribbly-td scribbly-align-right",
                                Alignment::Left | Alignment::None => {
                                    "scribbly-td scribbly-align-left"
                                }
                            },
                        )
                    };
                    self.out.push_str(tag);
                    self.opts
                        .push_class_attr(self.out, slot, None, Some(default_cls));
                    self.out.push('>');
                }
            }
            Tag::FootnoteDefinition(name) => {
                self.out.push_str("<div");
                self.opts.push_class_attr(
                    self.out,
                    "footnote_def",
                    Some("footnote-definition"),
                    Some("scribbly-footnote-def"),
                );
                self.out.push_str(" data-footnote=\"");
                push_escaped(self.out, name);
                self.out.push_str("\"><strong>[");
                push_escaped(self.out, name);
                self.out.push_str("]</strong> ");
            }
            Tag::MetadataBlock(_) => {
                self.in_metadata = true;
            }
            Tag::DefinitionList => self.out.push_str("<dl>\n"),
            Tag::DefinitionListTitle => self.out.push_str("<dt>"),
            Tag::DefinitionListDefinition => self.out.push_str("<dd>"),
            Tag::Superscript => self.out.push_str("<sup>"),
            Tag::Subscript => self.out.push_str("<sub>"),
            Tag::HtmlBlock => {}
        }
    }

    fn end_tag(&mut self, tag_end: &TagEnd) {
        match tag_end {
            TagEnd::Paragraph => {
                if let Some(item) = self.item_stack.last_mut() {
                    if item.in_suppressed_para {
                        item.in_suppressed_para = false;
                        return;
                    }
                }
                self.out.push_str("</p>\n");
            }
            TagEnd::Heading(level) => {
                self.close_dangling_spoiler();
                let close = match level {
                    HeadingLevel::H1 => "</h1>\n",
                    HeadingLevel::H2 => "</h2>\n",
                    HeadingLevel::H3 => "</h3>\n",
                    HeadingLevel::H4 => "</h4>\n",
                    HeadingLevel::H5 => "</h5>\n",
                    HeadingLevel::H6 => "</h6>\n",
                };
                self.out.push_str(close);
            }
            TagEnd::BlockQuote(_) => {
                let is_callout = self.blockquote_stack.pop().unwrap_or(false);
                if is_callout {
                    if self.is_semantic() {
                        self.out.push_str("</aside>\n");
                    } else {
                        self.out.push_str("</div></aside>\n");
                    }
                } else {
                    self.out.push_str("</blockquote>\n");
                }
            }
            TagEnd::CodeBlock => {}
            TagEnd::List(ordered) => {
                self.list_stack.pop();
                if *ordered {
                    self.out.push_str("</ol>\n");
                } else {
                    self.out.push_str("</ul>\n");
                }
            }
            TagEnd::Item => {
                self.close_dangling_spoiler();
                if let Some(item) = self.item_stack.pop() {
                    if item.is_task && !self.is_semantic() {
                        self.out.push_str("</span></li>");
                    } else if item.opened {
                        self.out.push_str("</li>\n");
                    }
                }
            }
            TagEnd::Emphasis => self.out.push_str("</em>"),
            TagEnd::Strong => self.out.push_str("</strong>"),
            TagEnd::Strikethrough => self.out.push_str("</del>"),
            TagEnd::Link => {
                if self.link_stack.pop() == Some(true) {
                    self.out.push_str("</a>");
                }
            }
            TagEnd::Image => {}
            TagEnd::TableHead => {
                if let Some(ts) = self.table_stack.last_mut() {
                    ts.in_head = false;
                }
                self.out.push_str("</tr></thead>");
            }
            TagEnd::TableRow => {
                self.out.push_str("</tr>");
            }
            TagEnd::TableCell => {
                self.close_dangling_spoiler();
                let in_head = self.table_stack.last().is_some_and(|ts| ts.in_head);
                if in_head {
                    self.out.push_str("</th>");
                } else {
                    self.out.push_str("</td>");
                }
            }
            TagEnd::Table => {
                if let Some(ts) = self.table_stack.pop() {
                    if ts.tbody_open {
                        self.out.push_str("</tbody>");
                    }
                }
                if self.is_semantic() {
                    self.out.push_str("</table>\n");
                } else {
                    self.out.push_str("</table></div>\n");
                }
            }
            TagEnd::FootnoteDefinition => {
                self.out.push_str("</div>\n");
            }
            TagEnd::MetadataBlock(_) => {
                self.in_metadata = false;
            }
            TagEnd::DefinitionList => self.out.push_str("</dl>\n"),
            TagEnd::DefinitionListTitle => self.out.push_str("</dt>\n"),
            TagEnd::DefinitionListDefinition => self.out.push_str("</dd>\n"),
            TagEnd::Superscript => self.out.push_str("</sup>"),
            TagEnd::Subscript => self.out.push_str("</sub>"),
            TagEnd::HtmlBlock => {}
        }
    }

    fn emit_code_block(&mut self) {
        let lang = self.code_block.lang.as_str();
        let code_trimmed = self
            .code_block
            .code
            .strip_suffix('\n')
            .unwrap_or(&self.code_block.code);

        if lang.eq_ignore_ascii_case("mermaid") {
            self.out.push_str("<pre class=\"mermaid\">");
            push_escaped(self.out, code_trimmed);
            self.out.push_str("</pre>\n");
            return;
        }

        let block_id_num = self.code_block_idx;
        self.code_block_idx += 1;

        let display_lang = if lang.is_empty() { "code" } else { lang };

        // Stack-fold sanitized CSS language class (`0` heap allocations for all languages <= 32B).
        let mut css_stack = [0u8; 32];
        let mut css_len = 0usize;
        let css_override: Option<&str> = if lang.eq_ignore_ascii_case("c++") {
            Some("cpp")
        } else if lang.eq_ignore_ascii_case("c#") {
            Some("csharp")
        } else {
            for &b in lang.as_bytes() {
                if (b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    && css_len < css_stack.len()
                {
                    css_stack[css_len] = b.to_ascii_lowercase();
                    css_len += 1;
                }
            }
            None
        };
        let css_lang = css_override
            .unwrap_or_else(|| std::str::from_utf8(&css_stack[..css_len]).unwrap_or(""));

        if self.is_semantic() {
            self.out.push_str("<pre");
            self.opts.push_class_attr(self.out, "code_pre", None, None);
            self.out.push_str("><code");
            if !css_lang.is_empty() {
                self.out.push_str(" class=\"language-");
                self.out.push_str(css_lang);
                self.out.push('"');
            }
            self.out.push('>');
            if self.opts.syntax_highlight && !lang.is_empty() {
                push_highlighted(self.out, lang, code_trimmed);
            } else {
                push_escaped_text(self.out, code_trimmed);
            }
            self.out.push_str("</code></pre>\n");
            return;
        }

        self.out.push_str("<div");
        self.opts
            .push_class_attr(self.out, "code_block", None, Some("scribbly-code"));
        self.out.push_str(">\n<div");
        self.opts
            .push_class_attr(self.out, "code_header", None, Some("scribbly-code-header"));
        self.out.push_str("><span class=\"scribbly-code-lang\">");
        push_escaped(self.out, display_lang);
        self.out
            .push_str("</span><button type=\"button\" class=\"scribbly-copy-btn\" data-scribbly-copy=\"scribbly-code-");
        push_u64(self.out, block_id_num as u64);
        self.out.push_str("\">");
        self.out.push_str(SVG_COPY);
        self.out.push_str(SVG_CHECK_COPY);
        self.out.push_str(
            "<span class=\"scribbly-copy-label\">Copy</span></button></div>\n<pre id=\"scribbly-code-",
        );
        push_u64(self.out, block_id_num as u64);
        self.out.push('"');
        self.opts
            .push_class_attr(self.out, "code_pre", None, Some("scribbly-code-pre"));
        self.out.push_str("><code");
        if !css_lang.is_empty() {
            self.out.push_str(" class=\"language-");
            self.out.push_str(css_lang);
            self.out.push('"');
        }
        self.out.push('>');
        if self.opts.syntax_highlight && !lang.is_empty() {
            push_highlighted(self.out, lang, code_trimmed);
        } else {
            push_escaped_text(self.out, code_trimmed);
        }
        self.out.push_str("</code></pre></div>\n");
    }

    fn push_local_image_figure(&mut self, src: &str, alt: &str, title: &str) {
        let alt_text = if alt.trim().is_empty() {
            "Image"
        } else {
            alt.trim()
        };
        self.out.push_str("<figure");
        self.opts
            .push_class_attr(self.out, "figure", None, Some("scribbly-figure"));
        self.out.push_str("><a href=\"");
        push_escaped_href(self.out, src);
        self.out
            .push_str("\" class=\"scribbly-image-link\" data-scribbly-lightbox-src=\"");
        push_escaped_href(self.out, src);
        self.out.push_str("\" data-scribbly-lightbox-alt=\"");
        push_escaped(self.out, alt_text);
        self.out.push_str("\"><img src=\"");
        push_escaped_href(self.out, src);
        self.out.push_str("\" alt=\"");
        push_escaped(self.out, alt_text);
        self.out.push('"');
        if !title.is_empty() {
            self.out.push_str(" title=\"");
            push_escaped(self.out, title);
            self.out.push('"');
        }
        self.out.push_str(" loading=\"lazy\"");
        self.opts
            .push_class_attr(self.out, "image", None, Some("scribbly-image"));
        self.out.push_str("></a></figure>\n");
    }

    fn emit_image(&mut self) {
        if self.active_image.is_local_image {
            if self.is_semantic() {
                let alt_trimmed = self.active_image.alt.trim();
                let alt_text = if alt_trimmed.is_empty() {
                    "Image"
                } else {
                    alt_trimmed
                };
                self.out.push_str("<img src=\"");
                push_escaped_href(self.out, &self.active_image.url);
                self.out.push_str("\" alt=\"");
                push_escaped(self.out, alt_text);
                self.out.push('"');
                if !self.active_image.title.is_empty() {
                    self.out.push_str(" title=\"");
                    push_escaped(self.out, &self.active_image.title);
                    self.out.push('"');
                }
                self.out.push_str(" loading=\"lazy\"");
                self.opts.push_class_attr(self.out, "image", None, None);
                self.out.push('>');
            } else {
                let url = std::mem::take(&mut self.active_image.url);
                let alt = std::mem::take(&mut self.active_image.alt);
                let title = std::mem::take(&mut self.active_image.title);
                self.push_local_image_figure(&url, &alt, &title);
                self.active_image.url = url;
                self.active_image.alt = alt;
                self.active_image.title = title;
            }
            return;
        }
        if self.opts.allow_external_images
            && is_safe_url(&self.active_image.url)
            && is_allowed_image_host(&self.active_image.url, &self.opts.image_host_allowlist)
        {
            let alt_trimmed = self.active_image.alt.trim();
            let alt_text = if alt_trimmed.is_empty() {
                "Image"
            } else {
                alt_trimmed
            };
            self.out.push_str("<img src=\"");
            push_escaped_href(self.out, &self.active_image.url);
            self.out.push_str("\" alt=\"");
            push_escaped(self.out, alt_text);
            self.out.push('"');
            if !self.active_image.title.is_empty() {
                self.out.push_str(" title=\"");
                push_escaped(self.out, &self.active_image.title);
                self.out.push('"');
            }
            self.out.push_str(" loading=\"lazy\"");
            self.opts.push_class_attr(
                self.out,
                "image",
                None,
                Some("scribbly-image scribbly-image-external"),
            );
            self.out.push('>');
            return;
        }
        if !self.active_image.alt.is_empty() {
            push_escaped(self.out, &self.active_image.alt);
        }
    }
}

/// Check if a raw line is a GFM table delimiter row (e.g. `| :--- | :---: |` or `--- | ---`).
fn is_gfm_table_sep_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || !trimmed.contains('-') || !trimmed.contains('|') {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

/// Escape unescaped `|` characters inside inline backtick spans ONLY on lines belonging to
/// a GFM table block (outside fenced code blocks).
///
/// Single-pass, zero-`Vec` streaming scanner: allocates nothing unless a table line actually
/// contains an unescaped `|` inside a backtick code span.
fn normalize_table_code_pipes(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    if scan_byte(bytes, b'|', 0) >= bytes.len() || scan_byte(bytes, b'`', 0) >= bytes.len() {
        return None;
    }

    let mut out: Option<String> = None;
    let mut in_fence = false;
    let mut fence_char = b'`';
    let mut fence_len = 0usize;
    let mut in_table = false;
    let mut prev_line: Option<(&str, usize, bool)> = None;
    let mut offset = 0usize;

    for raw_line in input.split_inclusive('\n') {
        let trimmed = raw_line.trim_start();
        let tb = trimmed.as_bytes();
        let mut is_fence_delim = false;

        if tb.len() >= 3 && (tb[0] == b'`' || tb[0] == b'~') {
            let fc = tb[0];
            let run = tb.iter().take_while(|&&c| c == fc).count();
            if run >= 3 {
                if !in_fence {
                    in_fence = true;
                    fence_char = fc;
                    fence_len = run;
                    in_table = false;
                    is_fence_delim = true;
                } else if fc == fence_char && run >= fence_len && trimmed[run..].trim().is_empty() {
                    in_fence = false;
                    is_fence_delim = true;
                }
            }
        }

        let has_pipe = !in_fence
            && !is_fence_delim
            && scan_byte(raw_line.as_bytes(), b'|', 0) < raw_line.len();

        // Check if this line is a GFM table separator row confirming `prev_line` as a table header.
        let started_table = if !in_table
            && has_pipe
            && prev_line.is_some_and(|(_, _, pp)| pp)
            && is_gfm_table_sep_line(raw_line)
        {
            if let Some((prev_str, prev_off, _)) = prev_line {
                in_table = true;
                // Back-patch the header line if it contained unescaped `|` inside backticks.
                if let Some(fixed_header) = escape_code_pipes_in_line(prev_str) {
                    let buf = out.get_or_insert_with(|| {
                        let mut s = String::with_capacity(input.len() + 32);
                        s.push_str(&input[..prev_off]);
                        s
                    });
                    // If `out` already copied `prev_str`, rewind before pushing `fixed_header`.
                    if buf.len() > prev_off && buf.ends_with(prev_str) {
                        buf.truncate(buf.len() - prev_str.len());
                    }
                    buf.push_str(&fixed_header);
                }
                true
            } else {
                false
            }
        } else {
            false
        };

        if in_table && !started_table && (!has_pipe || trimmed.is_empty()) {
            in_table = false;
        }

        if in_table && !started_table {
            if let Some(fixed) = escape_code_pipes_in_line(raw_line) {
                let buf = out.get_or_insert_with(|| {
                    let mut s = String::with_capacity(input.len() + 32);
                    s.push_str(&input[..offset]);
                    s
                });
                buf.push_str(&fixed);
                prev_line = Some((raw_line, offset, has_pipe));
                offset += raw_line.len();
                continue;
            }
        }

        if let Some(buf) = out.as_mut() {
            buf.push_str(raw_line);
        }
        prev_line = Some((raw_line, offset, has_pipe));
        offset += raw_line.len();
    }

    out
}

/// If `raw_line` contains an unescaped `|` inside inline backticks, return the escaped line.
fn escape_code_pipes_in_line(raw_line: &str) -> Option<String> {
    let lb = raw_line.as_bytes();
    if scan_byte(lb, b'`', 0) >= lb.len() {
        return None;
    }
    let mut i = 0usize;
    let mut in_code = false;
    let mut tick_run = 0usize;
    let mut line_buf: Option<String> = None;
    let mut last = 0usize;

    while i < lb.len() {
        if lb[i] == b'`' {
            let run = lb[i..].iter().take_while(|&&c| c == b'`').count();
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
        if in_code && lb[i] == b'|' && (i == 0 || lb[i - 1] != b'\\') {
            let buf = line_buf.get_or_insert_with(|| String::with_capacity(raw_line.len() + 8));
            buf.push_str(&raw_line[last..i]);
            buf.push_str("\\|");
            last = i + 1;
        }
        i += 1;
    }

    if let Some(mut buf) = line_buf {
        buf.push_str(&raw_line[last..]);
        Some(buf)
    } else {
        None
    }
}
