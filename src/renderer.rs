//! True streaming `pulldown-cmark` renderer producing semantic, theme-safe HTML.
//!
//! Architecture & invariants:
//! - O(paragraph) peak working memory: `CoalescingIter` merges adjacent `Event::Text` slices
//!   on the fly with a 1-event lookahead; only the active paragraph is buffered for standalone
//!   YouTube/X/attachment detection and cross-event `||**bold** spoiler||` pairing.
//! - Native GFM Alert callouts (`> [!NOTE|TIP|IMPORTANT|WARNING|CAUTION]`) emit styled callout asides.
//!   `.ui-prose-callout-*` `<aside>` blocks directly.
//! - Zero-JS server-side syntax highlighting (`highlight.rs`) on fenced code blocks.
//! - Strictly non-rounded `<table>` inside `<div class="overflow-x-auto my-4">`.
//! - All raw HTML events are escaped (`push_escaped`); URLs follow strict allowlist.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::io::{self, Write as IoWrite};

use memchr::memchr;

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, CowStr, Event, HeadingLevel, LinkType, Options,
    Parser, Tag, TagEnd,
};

use crate::embeds::{extract_x_status, extract_youtube_id, push_x_embed, push_youtube_embed};
use crate::escape::{
    is_allowed_image_host, is_external_http_url, is_forum_attachment_url, is_safe_url,
    push_escaped, push_escaped_href, push_escaped_text, strip_dangerous_unicode,
};
use crate::extract::slugify_heading;
use crate::highlight::push_highlighted;
use crate::inline::{push_inline_text, SPOILER_CLOSE_HTML};
use crate::{OutputStyle, RenderOptions};

const SVG_COPY: &str = "<svg class=\"copy-icon w-3.5 h-3.5\" aria-hidden=\"true\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.5\"><rect x=\"9\" y=\"9\" width=\"13\" height=\"13\" rx=\"2\" ry=\"2\"/><path d=\"M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1\"/></svg>";
const SVG_CHECK_COPY: &str = "<svg class=\"check-icon w-3.5 h-3.5 text-accent hidden\" aria-hidden=\"true\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"3\"><polyline points=\"20 6 9 17 4 12\"/></svg>";
const SVG_ACTION_OK: &str = "<svg class=\"w-3.5 h-3.5 shrink-0 block\" aria-hidden=\"true\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><polyline points=\"20 6 9 17 4 12\"></polyline></svg>";
const SVG_ACTION_NO: &str = "<svg class=\"w-3.5 h-3.5 shrink-0 block\" aria-hidden=\"true\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><line x1=\"18\" y1=\"6\" x2=\"6\" y2=\"18\"></line><line x1=\"6\" y1=\"6\" x2=\"18\" y2=\"18\"></line></svg>";

#[derive(Debug)]
enum ActiveLink {
    Normal {
        open: bool,
    },
    DraftAction {
        kind: DraftKind,
        id: u64,
        label: String,
    },
}

#[derive(Debug, Clone, Copy)]
enum DraftKind {
    StatusApproved,
    StatusRejected,
    ApproveDraft,
    RejectDraft,
}

#[derive(Debug)]
struct ActiveImage {
    url: String,
    alt: String,
    is_forum_attachment: bool,
}

#[derive(Debug)]
struct TableState {
    alignments: Vec<Alignment>,
    in_head: bool,
    tbody_open: bool,
    col_idx: usize,
}

#[derive(Debug)]
struct CodeBlockState {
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

/// Streaming iterator adapter that coalesces consecutive `Event::Text` events with O(1) memory
/// and supports tiny bounded lookahead (for `TaskListMarker` peeking after `Start(Item)`).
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

    fn pull_coalesced(&mut self) -> Option<Event<'a>> {
        let first = match self.pending.take() {
            Some(ev) => ev,
            None => {
                if self.eof {
                    return None;
                }
                match self.parser.next() {
                    Some(ev) => ev,
                    None => {
                        self.eof = true;
                        return None;
                    }
                }
            }
        };
        if let Event::Text(mut text) = first {
            let mut merged: Option<String> = None;
            loop {
                match self.parser.next() {
                    Some(Event::Text(next_t)) => {
                        let buf = merged.get_or_insert_with(|| {
                            let mut s = String::with_capacity(text.len() + next_t.len());
                            s.push_str(&text);
                            s
                        });
                        buf.push_str(&next_t);
                    }
                    Some(other) => {
                        self.pending = Some(other);
                        break;
                    }
                    None => {
                        self.eof = true;
                        break;
                    }
                }
            }
            if let Some(buf) = merged {
                text = CowStr::Boxed(buf.into_boxed_str());
            }
            Some(Event::Text(text))
        } else {
            Some(first)
        }
    }

    fn next_event(&mut self) -> Option<Event<'a>> {
        if let Some(ev) = self.lookahead.pop_front() {
            return Some(ev);
        }
        self.pull_coalesced()
    }

    fn ensure_lookahead(&mut self, count: usize) {
        while self.lookahead.len() < count {
            if let Some(ev) = self.pull_coalesced() {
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

    let mut stream = EventStream::new(Parser::new_ext(src, cmark_opts));
    let mut para_buf: Vec<Event<'_>> = Vec::with_capacity(16);
    let mut heading_buf: Vec<Event<'_>> = Vec::with_capacity(8);
    let mut plain_heading = String::with_capacity(64);

    let mut state = RendererState {
        out,
        opts,
        code_block_idx: 0,
        code_block: None,
        in_metadata: false,
        link_stack: Vec::new(),
        active_image: None,
        table_stack: Vec::new(),
        list_stack: Vec::new(),
        item_stack: Vec::new(),
        blockquote_stack: Vec::new(),
        seen_heading_slugs: HashMap::new(),
        spoiler_open: false,
    };

    // Stream document with O(paragraph) working memory.
    while let Some(ev) = stream.next_event() {
        // Flush bounded output buffer to streaming sink when >= 32 KiB
        if let Some(ref mut w) = sink {
            if state.out.len() >= 32_768 {
                w.write_all(state.out.as_bytes())?;
                state.out.clear();
            }
        }

        // 0. Buffer a single Heading (reusing `heading_buf` and `plain_heading`) to emit
        //    deterministic `id="..."` anchor slugs matching `extract_toc()`.
        if state.code_block.is_none() {
            if let Event::Start(Tag::Heading { level, .. }) = ev {
                heading_buf.clear();
                plain_heading.clear();
                while let Some(inner_ev) = stream.next_event() {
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
                let slug = if state.opts.heading_ids && !trimmed_heading.is_empty() {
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

        // 1. Buffer a single Paragraph (reusing `para_buf`) to handle:
        //    - Standalone YouTube/X/attachment paragraphs (outside tables/lists)
        //    - Cross-event `||**bold** spoiler||` pairing within any paragraph
        if state.code_block.is_none() && matches!(ev, Event::Start(Tag::Paragraph)) {
            para_buf.clear();
            let mut depth = 1usize;
            while let Some(inner_ev) = stream.next_event() {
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

            let can_standalone = state.table_stack.is_empty()
                && state.item_stack.is_empty()
                && state.blockquote_stack.is_empty();
            if can_standalone && state.try_render_standalone_paragraph(&para_buf) {
                continue;
            }

            state.start_tag(&Tag::Paragraph);
            state.render_inline_slice(&para_buf);
            state.close_dangling_spoiler();
            state.end_tag(&TagEnd::Paragraph);
            continue;
        }

        // 2. Peek 1–2 events after Start(Tag::Item) for GFM TaskListMarker
        if state.code_block.is_none() && matches!(ev, Event::Start(Tag::Item)) {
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
    code_block_idx: usize,
    code_block: Option<CodeBlockState>,
    in_metadata: bool,
    link_stack: Vec<ActiveLink>,
    active_image: Option<ActiveImage>,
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
            HeadingLevel::H1 => ("h1", "text-lg font-bold text-text-primary mt-4 mb-2"),
            HeadingLevel::H2 => ("h2", "text-base font-bold text-text-primary mt-3 mb-2"),
            HeadingLevel::H3 => (
                "h3",
                "text-sm font-semibold text-text-primary mt-2.5 mb-1.5",
            ),
            HeadingLevel::H4 => ("h4", "text-xs font-semibold text-text-secondary mt-2 mb-1"),
            HeadingLevel::H5 => ("h5", "text-xs font-semibold text-text-secondary mt-2 mb-1"),
            HeadingLevel::H6 => ("h6", "text-xs font-medium text-text-secondary mt-1.5 mb-1"),
        };
        self.out.push('<');
        self.out.push_str(tag_name);
        if let Some(slug) = id {
            self.out.push_str(" id=\"");
            push_escaped(self.out, slug);
            self.out.push('"');
        }
        if !self.is_semantic() {
            self.out.push_str(" class=\"");
            self.out.push_str(cls);
            self.out.push('"');
        }
        self.out.push('>');
    }
    /// Render a buffered inline event slice (such as a paragraph) with cross-event `||spoiler||` awareness.
    /// Pre-computes the last event containing `||` in one reverse pass so complexity stays strictly O(n).
    fn render_inline_slice(&mut self, slice: &[Event<'_>]) {
        let last_spoiler_ev_idx = slice.iter().rposition(|ev| match ev {
            Event::Text(t) => t.contains("||"),
            _ => false,
        });
        for (i, ev) in slice.iter().enumerate() {
            let has_later_delim =
                matches!(ev, Event::Text(_)) && last_spoiler_ev_idx.is_some_and(|last| last > i);
            self.process_event(ev, has_later_delim);
        }
    }

    #[inline]
    fn close_dangling_spoiler(&mut self) {
        if self.spoiler_open {
            self.out.push_str(SPOILER_CLOSE_HTML);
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
                    push_youtube_embed(self.out, vid, None);
                    return true;
                }
                if let Some((handle, tweet_id)) = extract_x_status(trimmed) {
                    push_x_embed(self.out, handle, tweet_id);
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
                        push_youtube_embed(self.out, vid, Some(&label));
                        return true;
                    }
                }
            }
        }

        // Case 3: Standalone forum attachment image `![alt](/forums/attachments/123)`
        if inner.len() >= 2 {
            if let (Event::Start(Tag::Image { dest_url, .. }), Event::End(TagEnd::Image)) =
                (&inner[0], &inner[inner.len() - 1])
            {
                if is_forum_attachment_url(dest_url)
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
                    self.push_forum_attachment_figure(dest_url.trim(), &alt);
                    return true;
                }
            }
        }

        false
    }

    fn open_list_item(&mut self, is_task: bool, checked: bool) {
        if self.is_semantic() {
            if is_task {
                if checked {
                    self.out.push_str(
                        "<li class=\"task-list-item\"><input type=\"checkbox\" checked disabled> ",
                    );
                } else {
                    self.out.push_str(
                        "<li class=\"task-list-item\"><input type=\"checkbox\" disabled> ",
                    );
                }
                self.item_stack.push(ListItemState {
                    is_task: true,
                    opened: true,
                    suppress_first_para: true,
                    in_suppressed_para: false,
                });
            } else {
                self.out.push_str("<li>");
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
            let box_html = if checked {
                "<span class=\"inline-flex items-center justify-center w-4 h-4 rounded-full bg-accent-container text-on-accent-container border border-accent-border text-xs mr-1.5 align-text-bottom shrink-0\" aria-hidden=\"true\">&#10003;</span>"
            } else {
                "<span class=\"inline-flex items-center justify-center w-4 h-4 rounded-full bg-surface-sunken border border-border-strong mr-1.5 align-text-bottom shrink-0\" aria-hidden=\"true\"></span>"
            };
            let text_cls = if checked {
                "line-through text-text-muted"
            } else {
                "text-text-primary"
            };
            self.out
                .push_str("<li class=\"list-none -ml-4 flex items-start gap-1\">");
            self.out.push_str(box_html);
            self.out.push_str("<span class=\"");
            self.out.push_str(text_cls);
            self.out.push_str("\">");
            self.item_stack.push(ListItemState {
                is_task: true,
                opened: true,
                suppress_first_para: true,
                in_suppressed_para: false,
            });
        } else {
            let li_cls = match self.list_stack.last() {
                Some(ListKind::Ordered) => "list-decimal ml-2",
                _ => "list-disc ml-2",
            };
            self.out.push_str("<li class=\"");
            self.out.push_str(li_cls);
            self.out.push_str("\">");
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

        // Inside fenced/indented code block: accumulate raw code bytes verbatim
        if let Some(cb) = self.code_block.as_mut() {
            match event {
                Event::Text(t) => cb.code.push_str(t),
                Event::End(TagEnd::CodeBlock) => {
                    let finished = self.code_block.take().expect("checked Some");
                    self.emit_code_block(&finished);
                }
                _ => {}
            }
            return;
        }

        // Inside an active image: collect alt text until End(Image)
        if let Some(img) = self.active_image.as_mut() {
            match event {
                Event::Text(t) | Event::Code(t) => img.alt.push_str(t),
                Event::SoftBreak | Event::HardBreak => img.alt.push(' '),
                Event::End(TagEnd::Image) => {
                    let finished = self.active_image.take().expect("checked Some");
                    self.emit_image(&finished);
                }
                _ => {}
            }
            return;
        }

        // Inside a custom draft action link: collect label text until End(Link)
        if let Some(ActiveLink::DraftAction { label, .. }) = self.link_stack.last_mut() {
            match event {
                Event::Text(t) | Event::Code(t) => {
                    label.push_str(t);
                    return;
                }
                Event::End(TagEnd::Link) => {
                    if let Some(ActiveLink::DraftAction { kind, id, label }) = self.link_stack.pop()
                    {
                        self.emit_draft_action(kind, id, &label);
                    }
                    return;
                }
                _ => return,
            }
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
                    in_link,
                    &mut self.spoiler_open,
                    has_later_spoiler_delim,
                );
            }
            Event::Code(code) => {
                if self.is_semantic() {
                    self.out.push_str("<code>");
                } else {
                    self.out.push_str(
                        "<code class=\"px-1.5 py-0.5 rounded-xl bg-surface-elevated border border-border-subtle font-mono text-xs text-accent\">",
                    );
                }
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
                if self.is_semantic() {
                    self.out.push_str("<hr>\n");
                } else {
                    self.out
                        .push_str("<hr class=\"border-border-subtle my-3\" />\n");
                }
            }
            Event::TaskListMarker(checked) => {
                if *checked {
                    self.out.push_str("&#9745; ");
                } else {
                    self.out.push_str("&#9744; ");
                }
            }
            Event::FootnoteReference(name) => {
                if self.is_semantic() {
                    self.out.push_str("<sup class=\"footnote-ref\">[");
                } else {
                    self.out
                        .push_str("<sup class=\"text-xs text-accent font-semibold\">[");
                }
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
                self.out.push_str("<p>");
            }
            Tag::Heading { level, .. } => {
                self.open_heading(*level, None);
            }
            Tag::BlockQuote(kind) => {
                if let Some(alert_kind) = kind {
                    let (variant, label) = match alert_kind {
                        BlockQuoteKind::Note => ("info", "Note"),
                        BlockQuoteKind::Tip => ("tip", "Tip"),
                        BlockQuoteKind::Important => ("info", "Important"),
                        BlockQuoteKind::Warning => ("warning", "Warning"),
                        BlockQuoteKind::Caution => ("danger", "Caution"),
                    };
                    self.blockquote_stack.push(true);
                    if self.is_semantic() {
                        self.out
                            .push_str("<aside class=\"markdown-alert markdown-alert-");
                        self.out.push_str(variant);
                        self.out.push_str("\"><p class=\"markdown-alert-title\">");
                        self.out.push_str(label);
                        self.out.push_str("</p>");
                    } else {
                        self.out
                            .push_str("<aside class=\"ui-prose-callout ui-prose-callout-");
                        self.out.push_str(variant);
                        self.out
                            .push_str("\"><div class=\"ui-prose-callout-title\">");
                        self.out.push_str(label);
                        self.out.push_str("</div><div>");
                    }
                } else {
                    self.blockquote_stack.push(false);
                    if self.is_semantic() {
                        self.out.push_str("<blockquote>\n");
                    } else {
                        self.out.push_str(
                            "<blockquote class=\"bg-surface-sunken border border-border-subtle rounded-xl px-3.5 py-2.5 text-text-secondary my-2\">",
                        );
                    }
                }
            }
            Tag::CodeBlock(kind) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code_block = Some(CodeBlockState {
                    lang,
                    code: String::new(),
                });
            }
            Tag::List(start_num) => match start_num {
                None => {
                    self.list_stack.push(ListKind::Unordered);
                    if self.is_semantic() {
                        self.out.push_str("<ul>\n");
                    } else {
                        self.out.push_str(
                            "<ul class=\"list-disc pl-6 my-2 space-y-1 text-text-primary\">",
                        );
                    }
                }
                Some(1) => {
                    self.list_stack.push(ListKind::Ordered);
                    if self.is_semantic() {
                        self.out.push_str("<ol>\n");
                    } else {
                        self.out.push_str(
                            "<ol class=\"list-decimal pl-6 my-2 space-y-1 text-text-primary\">",
                        );
                    }
                }
                Some(n) => {
                    self.list_stack.push(ListKind::Ordered);
                    self.out.push_str("<ol start=\"");
                    let _ = write!(self.out, "{n}");
                    if self.is_semantic() {
                        self.out.push_str("\">\n");
                    } else {
                        self.out.push_str(
                            "\" class=\"list-decimal pl-6 my-2 space-y-1 text-text-primary\">",
                        );
                    }
                }
            },
            Tag::Item => {
                self.open_list_item(false, false);
            }
            Tag::Emphasis => {
                if self.is_semantic() {
                    self.out.push_str("<em>");
                } else {
                    self.out
                        .push_str("<em class=\"italic text-text-secondary\">");
                }
            }
            Tag::Strong => {
                if self.is_semantic() {
                    self.out.push_str("<strong>");
                } else {
                    self.out
                        .push_str("<strong class=\"font-bold text-text-primary\">");
                }
            }
            Tag::Strikethrough => {
                if self.is_semantic() {
                    self.out.push_str("<del>");
                } else {
                    self.out
                        .push_str("<del class=\"line-through text-text-muted\">");
                }
            }
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => {
                let raw_url = dest_url.trim();
                if *link_type != LinkType::Email {
                    if let Some((kind, id)) = parse_draft_action(raw_url) {
                        self.link_stack.push(ActiveLink::DraftAction {
                            kind,
                            id,
                            label: String::new(),
                        });
                        return;
                    }
                }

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
                    if self.is_semantic() {
                        self.out.push('"');
                    } else {
                        self.out
                            .push_str("\" class=\"text-accent hover:underline font-medium\"");
                    }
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
                    self.link_stack.push(ActiveLink::Normal { open: true });
                } else {
                    self.link_stack.push(ActiveLink::Normal { open: false });
                }
            }
            Tag::Image { dest_url, .. } => {
                let raw_url = dest_url.trim().to_string();
                let is_forum_attachment = is_forum_attachment_url(&raw_url);
                self.active_image = Some(ActiveImage {
                    url: raw_url,
                    alt: String::new(),
                    is_forum_attachment,
                });
            }
            Tag::Table(alignments) => {
                if self.is_semantic() {
                    self.out.push_str("<table>\n");
                } else {
                    self.out.push_str(
                        "<div class=\"overflow-x-auto my-4\"><table class=\"min-w-full border-collapse border border-border-subtle text-sm text-text-primary\">",
                    );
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
                if self.is_semantic() {
                    self.out.push_str("<thead><tr>");
                } else {
                    self.out.push_str(
                        "<thead><tr class=\"bg-surface-elevated border-b border-border-strong\">",
                    );
                }
            }
            Tag::TableRow => {
                if let Some(ts) = self.table_stack.last_mut() {
                    if !ts.tbody_open {
                        self.out.push_str("<tbody>");
                        ts.tbody_open = true;
                    }
                    ts.col_idx = 0;
                }
                if self.is_semantic() {
                    self.out.push_str("<tr>");
                } else {
                    self.out.push_str(
                        "<tr class=\"border-b border-border-subtle hover:bg-surface-elevated/40\">",
                    );
                }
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
                    let tag = if in_head { "<th" } else { "<td" };
                    self.out.push_str(tag);
                    match align {
                        Alignment::Left => self.out.push_str(" align=\"left\">"),
                        Alignment::Center => self.out.push_str(" align=\"center\">"),
                        Alignment::Right => self.out.push_str(" align=\"right\">"),
                        Alignment::None => self.out.push('>'),
                    }
                } else {
                    let align_cls = match align {
                        Alignment::Center => "text-center",
                        Alignment::Right => "text-right",
                        Alignment::Left | Alignment::None => "text-left",
                    };
                    if in_head {
                        self.out
                            .push_str("<th class=\"px-4 py-2.5 font-semibold text-text-primary ");
                        self.out.push_str(align_cls);
                        self.out.push_str("\">");
                    } else {
                        self.out.push_str("<td class=\"px-4 py-2 ");
                        self.out.push_str(align_cls);
                        self.out.push_str("\">");
                    }
                }
            }
            Tag::FootnoteDefinition(name) => {
                if self.is_semantic() {
                    self.out
                        .push_str("<div class=\"footnote-definition\" data-footnote=\"");
                    push_escaped(self.out, name);
                    self.out.push_str("\"><strong>[");
                    push_escaped(self.out, name);
                    self.out.push_str("]</strong> ");
                } else {
                    self.out.push_str(
                        "<div class=\"text-xs text-text-secondary border-t border-border-subtle mt-3 pt-2\" data-footnote=\"",
                    );
                    push_escaped(self.out, name);
                    self.out
                        .push_str("\"><strong class=\"text-text-primary mr-1\">[");
                    push_escaped(self.out, name);
                    self.out.push_str("]</strong>");
                }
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
                if let Some(ActiveLink::Normal { open: true }) = self.link_stack.pop() {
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

    fn emit_code_block(&mut self, cb: &CodeBlockState) {
        let lang_lower = cb.lang.to_ascii_lowercase();
        let code_trimmed = cb.code.strip_suffix('\n').unwrap_or(&cb.code);

        if lang_lower == "mermaid" {
            self.out.push_str("<pre class=\"mermaid\">");
            push_escaped(self.out, code_trimmed);
            self.out.push_str("</pre>\n");
            return;
        }

        let block_id_num = self.code_block_idx;
        self.code_block_idx += 1;

        let display_lang = if cb.lang.is_empty() {
            "code"
        } else {
            cb.lang.as_str()
        };

        let css_lang: String = match lang_lower.as_str() {
            "c++" => "cpp".to_string(),
            "c#" => "csharp".to_string(),
            other => other
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect(),
        };

        if self.is_semantic() {
            self.out.push_str("<pre><code");
            if !css_lang.is_empty() {
                self.out.push_str(" class=\"language-");
                self.out.push_str(&css_lang);
                self.out.push('"');
            }
            self.out.push('>');
            if self.opts.syntax_highlight && !cb.lang.is_empty() {
                push_highlighted(self.out, &cb.lang, code_trimmed);
            } else {
                push_escaped_text(self.out, code_trimmed);
            }
            self.out.push_str("</code></pre>\n");
            return;
        }

        self.out.push_str(
            "<div class=\"code-block-container my-4 rounded-3xl overflow-hidden border border-border-subtle bg-surface-sunken shadow-sm font-mono text-xs select-text\">\n<div class=\"code-block-header flex items-center justify-between px-4 py-1.5 bg-surface-elevated/60 border-b border-border-subtle text-text-secondary select-none\"><span class=\"text-xs font-bold uppercase tracking-wider\">",
        );
        push_escaped(self.out, display_lang);
        self.out
            .push_str("</span><button type=\"button\" data-copy-target=\"code-block-");
        let _ = write!(self.out, "{block_id_num}");
        self.out.push_str(
            "\" class=\"flex items-center gap-1 hover:text-text-primary transition-all text-xs font-semibold cursor-pointer\">",
        );
        self.out.push_str(SVG_COPY);
        self.out.push_str(SVG_CHECK_COPY);
        self.out.push_str(
            "<span class=\"copy-label\">Copy</span></button></div>\n<pre id=\"code-block-",
        );
        let _ = write!(self.out, "{block_id_num}");
        self.out
            .push_str("\" class=\"p-4 overflow-x-auto text-text-primary\"><code");
        if !css_lang.is_empty() {
            self.out.push_str(" class=\"language-");
            self.out.push_str(&css_lang);
            self.out.push('"');
        }
        self.out.push('>');
        if self.opts.syntax_highlight && !cb.lang.is_empty() {
            push_highlighted(self.out, &cb.lang, code_trimmed);
        } else {
            push_escaped(self.out, code_trimmed);
        }
        self.out.push_str("</code></pre></div>\n");
    }

    fn push_forum_attachment_figure(&mut self, src: &str, alt: &str) {
        let alt_text = if alt.trim().is_empty() {
            "Forum attachment"
        } else {
            alt.trim()
        };
        self.out.push_str("<figure class=\"my-3\"><a href=\"");
        push_escaped(self.out, src);
        self.out.push_str("\" data-lightbox-src=\"");
        push_escaped(self.out, src);
        self.out.push_str("\" data-lightbox-alt=\"");
        push_escaped(self.out, alt_text);
        self.out.push_str(
            "\" class=\"inline-block rounded-3xl overflow-hidden border border-border-subtle bg-surface-sunken\"><img src=\"",
        );
        push_escaped(self.out, src);
        self.out.push_str("\" alt=\"");
        push_escaped(self.out, alt_text);
        self.out.push_str(
            "\" loading=\"lazy\" class=\"max-h-96 w-auto object-contain block\" /></a></figure>\n",
        );
    }

    fn emit_image(&mut self, img: &ActiveImage) {
        if img.is_forum_attachment {
            self.push_forum_attachment_figure(&img.url, &img.alt);
            return;
        }
        if self.opts.allow_external_images
            && is_safe_url(&img.url)
            && is_allowed_image_host(&img.url, &self.opts.image_host_allowlist)
        {
            let alt_text = if img.alt.trim().is_empty() {
                "Image"
            } else {
                img.alt.trim()
            };
            self.out.push_str("<img src=\"");
            push_escaped_href(self.out, &img.url);
            self.out.push_str("\" alt=\"");
            push_escaped(self.out, alt_text);
            if self.is_semantic() {
                self.out.push_str("\" loading=\"lazy\">");
            } else {
                self.out.push_str(
                    "\" loading=\"lazy\" class=\"max-w-full max-h-96 rounded-xl border border-border-subtle my-2\" />",
                );
            }
            return;
        }
        if !img.alt.is_empty() {
            push_escaped(self.out, &img.alt);
        }
    }

    fn emit_draft_action(&mut self, kind: DraftKind, id: u64, label: &str) {
        match kind {
            DraftKind::StatusApproved | DraftKind::StatusRejected => {
                let is_ok = matches!(kind, DraftKind::StatusApproved);
                let color = if is_ok {
                    "text-status-success"
                } else {
                    "text-status-danger"
                };
                let svg = if is_ok { SVG_ACTION_OK } else { SVG_ACTION_NO };
                self.out
                    .push_str("<span class=\"inline-flex items-center gap-1.5 text-xs font-bold ");
                self.out.push_str(color);
                self.out
                    .push_str(" py-0.5 leading-none font-sans my-0.5\">");
                self.out.push_str(svg);
                self.out
                    .push_str("<span class=\"leading-none pt-[0.5px]\">");
                push_escaped(self.out, label);
                self.out.push_str("</span></span>");
            }
            DraftKind::ApproveDraft | DraftKind::RejectDraft => {
                let is_approve = matches!(kind, DraftKind::ApproveDraft);
                let act = if is_approve { "approve" } else { "reject" };
                let color = if is_approve {
                    "bg-status-success-bg text-status-success border border-status-success-border"
                } else {
                    "bg-status-danger-bg text-status-danger border border-status-danger-border"
                };
                let svg = if is_approve {
                    SVG_ACTION_OK
                } else {
                    SVG_ACTION_NO
                };
                let mr = if is_approve { "mr-1 " } else { "" };

                self.out.push_str("<span data-draft-container=\"true\" class=\"inline-block\"><button type=\"button\" data-draft-action=\"");
                self.out.push_str(act);
                self.out.push_str("\" data-draft-id=\"");
                let _ = write!(self.out, "{id}");
                self.out.push_str("\" class=\"inline-flex items-center justify-center gap-1 px-2 py-1 rounded-xl text-xs font-bold leading-none ");
                self.out.push_str(color);
                self.out.push_str(" transition duration-200 shadow-sm ");
                self.out.push_str(mr);
                self.out.push_str("cursor-pointer font-sans my-0.5\">");
                self.out.push_str(svg);
                self.out
                    .push_str("<span class=\"leading-none pt-[0.5px]\">");
                push_escaped(self.out, label);
                self.out.push_str("</span></button></span>");
            }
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
    if memchr(b'|', bytes).is_none() || memchr(b'`', bytes).is_none() {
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

        let has_pipe = !in_fence && !is_fence_delim && memchr(b'|', raw_line.as_bytes()).is_some();

        // Check if this line is a GFM table separator row confirming `prev_line` as a table header.
        let started_table = if !in_table && has_pipe && is_gfm_table_sep_line(raw_line) {
            if let Some((prev_str, prev_off, prev_pipe)) = prev_line {
                if prev_pipe {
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
    memchr(b'`', lb)?;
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

fn parse_draft_action(url: &str) -> Option<(DraftKind, u64)> {
    let rest = url.strip_prefix("action:")?;
    let (kind_str, id_str) = rest.split_once(':')?;
    let id: u64 = id_str.parse().ok()?;
    let kind = match kind_str {
        "status_approved" => DraftKind::StatusApproved,
        "status_rejected" => DraftKind::StatusRejected,
        "approve_draft" => DraftKind::ApproveDraft,
        "reject_draft" => DraftKind::RejectDraft,
        _ => return None,
    };
    Some((kind, id))
}
