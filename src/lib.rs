//! `scribbly-md` — Unified Cross-Platform CommonMark + GFM Markdown Engine.
//!
//! Exposed as:
//! - Rust library (`rlib`) for OCR/document pipelines, CLIs, and backend services.
//! - Native C-ABI shared library (`libscribbly_md.so` / `.dylib` / `.dll`) consumed in-process via FFI (`bindings/php/`).
//! - Zero-dependency WebAssembly module (`wasm32-unknown-unknown`).
//!
//! Safety invariants:
//! - Hard 2 MiB input ceiling (`MAX_INPUT_BYTES`) protects FPM/WASM/Android workers from paste bombs.
//! - Every `extern "C"` entrypoint wraps work in `std::panic::catch_unwind`.
//! - Memory returned by C-ABI functions MUST be freed via `scribbly_md_free(ptr, len)`.
//! - Raw HTML in Markdown is always escaped; URLs are strictly allowlisted.

#[forbid(unsafe_code)]
mod embeds;
#[forbid(unsafe_code)]
mod emoji;
#[forbid(unsafe_code)]
mod escape;
#[forbid(unsafe_code)]
mod extract;
#[forbid(unsafe_code)]
mod highlight;
#[forbid(unsafe_code)]
mod inline;
#[forbid(unsafe_code)]
mod normalize;
#[forbid(unsafe_code)]
mod renderer;
mod simd;

use std::collections::HashMap;
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::slice;

use serde::Deserialize;

pub use extract::{
    chunk_markdown, extract_frontmatter, extract_plain_text, extract_toc, Frontmatter,
    MarkdownChunk, TocEntry,
};
pub use highlight::{highlight_ranges, HighlightRange};
pub use normalize::normalize_markdown;

/// Incremented when C-ABI surface changes (`5`: Semantic default, `FLAG_UTILITY` on bit 0,
/// local images / spoilers / emoji flags, `<img title>`, zero private-app residue).
pub const SCRIBBLY_MD_ABI_VERSION: u32 = 5;

// Bitmask flags for `scribbly_md_render_flags` (zero-JSON C-ABI / PHP FFI fast path)
pub const SCRIBBLY_FLAG_UTILITY: u32 = 1 << 0;
pub const SCRIBBLY_FLAG_SOFT_BREAKS: u32 = 1 << 1;
pub const SCRIBBLY_FLAG_AUTO_EMBEDS: u32 = 1 << 2;
pub const SCRIBBLY_FLAG_AUTOLINK_URLS: u32 = 1 << 3;
pub const SCRIBBLY_FLAG_SYNTAX_HIGHLIGHT: u32 = 1 << 4;
pub const SCRIBBLY_FLAG_HEADING_IDS: u32 = 1 << 5;
pub const SCRIBBLY_FLAG_ALLOW_EXTERNAL_IMAGES: u32 = 1 << 6;
pub const SCRIBBLY_FLAG_SMART_PUNCTUATION: u32 = 1 << 7;
pub const SCRIBBLY_FLAG_FRONTMATTER: u32 = 1 << 8;
pub const SCRIBBLY_FLAG_MATH: u32 = 1 << 9;
pub const SCRIBBLY_FLAG_DEFINITION_LISTS: u32 = 1 << 10;
pub const SCRIBBLY_FLAG_SUB_SUP: u32 = 1 << 11;
pub const SCRIBBLY_FLAG_WIKILINKS: u32 = 1 << 12;
pub const SCRIBBLY_FLAG_ALLOW_LOCAL_IMAGES: u32 = 1 << 13;
pub const SCRIBBLY_FLAG_SPOILERS: u32 = 1 << 14;
pub const SCRIBBLY_FLAG_EMOJI_SHORTCODES: u32 = 1 << 15;

/// Maximum input payload accepted over FFI/WASM (2 MiB) to guard worker memory.
pub const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct MentionTarget {
    pub username: String,
    pub href: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputStyle {
    /// Clean, minimal semantic HTML5 with no CSS framework utility classes (default).
    #[default]
    Semantic,
    /// Styled utility-class HTML with copyable code-block headers and styled callouts/tables.
    Utility,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RenderOptions {
    /// HTML output style: `"semantic"` (default, clean framework-free HTML5) or `"utility"`.
    pub output_style: OutputStyle,
    /// Convert single `\n` soft breaks inside paragraphs to `<br>` (false in docs default; true in `chat()`).
    pub soft_breaks: bool,
    /// Auto-embed standalone YouTube & X/Twitter URLs on their own line.
    pub auto_embeds: bool,
    /// Auto-link inline bare `http(s)://` URLs inside prose (skips code blocks & active links).
    pub autolink_urls: bool,
    /// Zero-JS server-side syntax highlighting on fenced code blocks.
    pub syntax_highlight: bool,
    /// Emit deterministic `id="slug"` anchors on `<h1>`..`<h6>` (matches `extract_toc()`).
    pub heading_ids: bool,
    /// Permit safe external `http(s)://` images.
    pub allow_external_images: bool,
    /// Permit safe root-relative local image paths (`/path/...`, rejecting `//`, `..`, `\`, controls).
    pub allow_local_images: bool,
    /// Convert ASCII quotes/dashes to smart typographic punctuation.
    pub smart_punctuation: bool,
    /// Parse and omit YAML (`---`) / TOML (`+++`) frontmatter blocks from HTML output.
    pub frontmatter: bool,
    /// Enable `$inline$` and `$$display$$` LaTeX math passthrough spans/divs.
    pub math: bool,
    /// Enable definition lists (`<dl>`, `<dt>`, `<dd>`).
    pub definition_lists: bool,
    /// Enable `~subscript~` and `^superscript^` tags.
    pub sub_sup: bool,
    /// Enable `[[Page]]` and `[[Page|Label]]` wikilinks.
    pub wikilinks: bool,
    /// Enable `||spoiler||` inline spans (interactive toggle `<button>` in Utility mode).
    pub spoilers: bool,
    /// Enable `:shortcode:` Unicode emoji replacement.
    pub emoji_shortcodes: bool,
    /// Optional prefix allowlist for local images when `allow_local_images` is true
    /// (e.g. `["/uploads/", "/assets/"]`). Empty = allow any safe root-relative path.
    pub local_image_prefixes: Vec<String>,
    /// Optional host allowlist for external images when `allow_external_images` is true
    /// (e.g. `["cdn.example.com", ".example.org"]`). Empty = allow any safe http(s) host.
    /// Prevents zero-click Markdown image data exfiltration in AI chat UIs.
    pub image_host_allowlist: Vec<String>,
    /// Pre-resolved lowercase username -> MentionTarget map passed from callers (avoids FFI callbacks).
    pub mentions: HashMap<String, MentionTarget>,
    /// Optional per-slot CSS class overrides (e.g. `{"h1": "title", "link": "prose-link"}`).
    /// Values are HTML-attribute-escaped on emission; an empty string suppresses the default class.
    pub class_overrides: HashMap<String, String>,
}

impl RenderOptions {
    /// Look up an optional per-slot CSS class override (zero-cost fast path when empty).
    #[inline]
    pub(crate) fn class_override(&self, slot: &str) -> Option<&str> {
        if self.class_overrides.is_empty() {
            None
        } else {
            self.class_overrides.get(slot).map(String::as_str)
        }
    }

    /// Emit ` class="..."` using `class_overrides[slot]` when present (HTML-escaped),
    /// otherwise falling back to the style's trusted static default class (if any).
    #[inline]
    pub(crate) fn push_class_attr(
        &self,
        out: &mut String,
        slot: &str,
        default_semantic: Option<&str>,
        default_utility: Option<&str>,
    ) {
        if let Some(custom) = self.class_override(slot) {
            if !custom.is_empty() {
                out.push_str(" class=\"");
                escape::push_escaped(out, custom);
                out.push('"');
            }
            return;
        }
        let def = match self.output_style {
            OutputStyle::Semantic => default_semantic,
            OutputStyle::Utility => default_utility,
        };
        if let Some(cls) = def {
            if !cls.is_empty() {
                out.push_str(" class=\"");
                out.push_str(cls);
                out.push('"');
            }
        }
    }
    /// Preset for interactive chat/forum UIs: soft breaks, auto-embeds, spoilers, emoji, and highlighting.
    pub fn chat() -> Self {
        Self {
            output_style: OutputStyle::Semantic,
            soft_breaks: true,
            auto_embeds: true,
            autolink_urls: true,
            syntax_highlight: true,
            heading_ids: true,
            frontmatter: true,
            spoilers: true,
            emoji_shortcodes: true,
            ..Self::default()
        }
    }

    /// Strict CommonMark + GFM preset with extensions, autolink, highlighting, spoilers, and emoji disabled.
    pub fn strict_gfm() -> Self {
        Self {
            output_style: OutputStyle::Semantic,
            soft_breaks: false,
            auto_embeds: false,
            autolink_urls: false,
            syntax_highlight: false,
            heading_ids: false,
            frontmatter: false,
            spoilers: false,
            emoji_shortcodes: false,
            ..Self::default()
        }
    }

    /// Construct `RenderOptions` directly from a packed `SCRIBBLY_FLAG_*` bitmask (zero JSON parsing).
    #[inline]
    pub fn from_flags(flags: u32) -> Self {
        Self {
            output_style: if (flags & SCRIBBLY_FLAG_UTILITY) != 0 {
                OutputStyle::Utility
            } else {
                OutputStyle::Semantic
            },
            soft_breaks: (flags & SCRIBBLY_FLAG_SOFT_BREAKS) != 0,
            auto_embeds: (flags & SCRIBBLY_FLAG_AUTO_EMBEDS) != 0,
            autolink_urls: (flags & SCRIBBLY_FLAG_AUTOLINK_URLS) != 0,
            syntax_highlight: (flags & SCRIBBLY_FLAG_SYNTAX_HIGHLIGHT) != 0,
            heading_ids: (flags & SCRIBBLY_FLAG_HEADING_IDS) != 0,
            allow_external_images: (flags & SCRIBBLY_FLAG_ALLOW_EXTERNAL_IMAGES) != 0,
            allow_local_images: (flags & SCRIBBLY_FLAG_ALLOW_LOCAL_IMAGES) != 0,
            smart_punctuation: (flags & SCRIBBLY_FLAG_SMART_PUNCTUATION) != 0,
            frontmatter: (flags & SCRIBBLY_FLAG_FRONTMATTER) != 0,
            math: (flags & SCRIBBLY_FLAG_MATH) != 0,
            definition_lists: (flags & SCRIBBLY_FLAG_DEFINITION_LISTS) != 0,
            sub_sup: (flags & SCRIBBLY_FLAG_SUB_SUP) != 0,
            wikilinks: (flags & SCRIBBLY_FLAG_WIKILINKS) != 0,
            spoilers: (flags & SCRIBBLY_FLAG_SPOILERS) != 0,
            emoji_shortcodes: (flags & SCRIBBLY_FLAG_EMOJI_SHORTCODES) != 0,
            local_image_prefixes: Vec::new(),
            image_host_allowlist: Vec::new(),
            mentions: HashMap::new(),
            class_overrides: HashMap::new(),
        }
    }
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            output_style: OutputStyle::Semantic,
            soft_breaks: false,
            auto_embeds: false,
            autolink_urls: true,
            syntax_highlight: true,
            heading_ids: true,
            allow_external_images: false,
            allow_local_images: false,
            smart_punctuation: false,
            frontmatter: true,
            math: false,
            definition_lists: false,
            sub_sup: false,
            wikilinks: false,
            spoilers: true,
            emoji_shortcodes: true,
            local_image_prefixes: Vec::new(),
            image_host_allowlist: Vec::new(),
            mentions: HashMap::new(),
            class_overrides: HashMap::new(),
        }
    }
}

/// Primary Rust API: parse CommonMark + GFM + extensions into theme-safe HTML.
pub fn render_markdown(input: &str, opts: &RenderOptions) -> String {
    renderer::render(input, opts)
}

/// Streaming Rust API: render Markdown directly into any `std::io::Write` sink using a bounded
/// 64 KiB scratch buffer (avoids allocating the full HTML string in RAM on large documents).
pub fn render_markdown_to_writer<W: std::io::Write>(
    input: &str,
    opts: &RenderOptions,
    writer: &mut W,
) -> std::io::Result<()> {
    renderer::render_to_writer(input, opts, writer)
}

/// C-ABI return struct matching `include/scribbly_md.h`.
#[repr(C)]
pub struct ScribblyMdResult {
    pub ptr: *mut c_char,
    pub len: usize,
    pub err: u32,
}

impl ScribblyMdResult {
    const fn empty_ok() -> Self {
        Self {
            ptr: std::ptr::null_mut(),
            len: 0,
            err: 0,
        }
    }

    const fn error(code: u32) -> Self {
        Self {
            ptr: std::ptr::null_mut(),
            len: 0,
            err: code,
        }
    }

    fn from_string(s: String) -> Self {
        if s.is_empty() {
            return Self::empty_ok();
        }
        let boxed: Box<[u8]> = s.into_bytes().into_boxed_slice();
        let len = boxed.len();
        let ptr = Box::into_raw(boxed).cast::<c_char>();
        Self { ptr, len, err: 0 }
    }
}

/// Return the C-ABI version so callers can assert header/library parity on startup.
#[no_mangle]
pub extern "C" fn scribbly_md_abi_version() -> u32 {
    SCRIBBLY_MD_ABI_VERSION
}

/// Shared panic-safe input reader for all C-ABI entrypoints.
unsafe fn run_c_abi<F>(input: *const c_char, input_len: usize, f: F) -> ScribblyMdResult
where
    F: FnOnce(&str) -> String,
{
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if input_len == 0 {
            return ScribblyMdResult::empty_ok();
        }
        if input.is_null() {
            return ScribblyMdResult::error(1);
        }
        if input_len > MAX_INPUT_BYTES {
            return ScribblyMdResult::error(3);
        }
        // SAFETY: caller guarantees `input` is valid for `input_len` readable bytes.
        let raw_bytes = unsafe { slice::from_raw_parts(input.cast::<u8>(), input_len) };
        let md_str = String::from_utf8_lossy(raw_bytes);
        ScribblyMdResult::from_string(f(md_str.as_ref()))
    }));
    match outcome {
        Ok(res) => res,
        Err(_) => ScribblyMdResult::error(2),
    }
}

/// Render UTF-8 Markdown into HTML via C-ABI.
///
/// # Safety
/// - Caller guarantees valid pointers for given lengths and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_render(
    input: *const c_char,
    input_len: usize,
    opts_json: *const c_char,
    opts_len: usize,
) -> ScribblyMdResult {
    run_c_abi(input, input_len, |md| {
        let opts = if !opts_json.is_null() && opts_len > 0 {
            // SAFETY: caller guarantees `opts_json` is valid for `opts_len` bytes.
            let opt_bytes = unsafe { slice::from_raw_parts(opts_json.cast::<u8>(), opts_len) };
            serde_json::from_slice::<RenderOptions>(opt_bytes).unwrap_or_default()
        } else {
            RenderOptions::default()
        };
        render_markdown(md, &opts)
    })
}

/// Extract TTS/search-clean plain text from Markdown via C-ABI.
///
/// # Safety
/// - Caller guarantees valid input pointer and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_plain_text(
    input: *const c_char,
    input_len: usize,
) -> ScribblyMdResult {
    run_c_abi(input, input_len, extract_plain_text)
}

/// Extract deterministic heading outline (`Vec<TocEntry>`) as JSON via C-ABI.
///
/// # Safety
/// - Caller guarantees valid input pointer and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_toc_json(
    input: *const c_char,
    input_len: usize,
) -> ScribblyMdResult {
    run_c_abi(input, input_len, |md| {
        let toc = extract_toc(md);
        serde_json::to_string(&toc).unwrap_or_else(|_| "[]".to_string())
    })
}

/// Normalize and repair noisy/OCR Markdown (tables, headings, fences, blank lines) via C-ABI.
///
/// # Safety
/// - Caller guarantees valid input pointer and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_normalize(
    input: *const c_char,
    input_len: usize,
) -> ScribblyMdResult {
    run_c_abi(input, input_len, normalize_markdown)
}

/// Split Markdown into heading-aware RAG chunks as JSON via C-ABI.
///
/// # Safety
/// - Caller guarantees valid input pointer and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_chunks_json(
    input: *const c_char,
    input_len: usize,
    max_chars: usize,
) -> ScribblyMdResult {
    run_c_abi(input, input_len, |md| {
        let limit = if max_chars == 0 { 1200 } else { max_chars };
        let chunks = chunk_markdown(md, limit);
        serde_json::to_string(&chunks).unwrap_or_else(|_| "[]".to_string())
    })
}

/// Extract YAML (`---`) or TOML (`+++`) frontmatter as JSON (`null` when absent) via C-ABI.
///
/// # Safety
/// - Caller guarantees valid input pointer and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_frontmatter_json(
    input: *const c_char,
    input_len: usize,
) -> ScribblyMdResult {
    run_c_abi(input, input_len, |md| {
        let fm = extract_frontmatter(md);
        serde_json::to_string(&fm).unwrap_or_else(|_| "null".to_string())
    })
}

/// Render UTF-8 Markdown into HTML via zero-JSON bitmask flags (`SCRIBBLY_FLAG_*`).
/// Eliminates JSON serialization/deserialization overhead on hot FFI paths (e.g. PHP 8.2+ FFI).
///
/// # Safety
/// - Caller guarantees valid input pointer and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_render_flags(
    input: *const c_char,
    input_len: usize,
    flags: u32,
) -> ScribblyMdResult {
    run_c_abi(input, input_len, |md| {
        let opts = RenderOptions::from_flags(flags);
        render_markdown(md, &opts)
    })
}

/// Extract syntax-highlight token byte ranges as JSON for the CSS Custom Highlight API.
///
/// # Safety
/// - Caller guarantees valid `lang` and `code` pointers and MUST call `scribbly_md_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_highlight_ranges_json(
    lang: *const c_char,
    lang_len: usize,
    code: *const c_char,
    code_len: usize,
) -> ScribblyMdResult {
    run_c_abi(code, code_len, |code_str| {
        let lang_str = if !lang.is_null() && lang_len > 0 {
            // SAFETY: caller guarantees `lang` is valid for `lang_len` readable bytes.
            let lb = unsafe { slice::from_raw_parts(lang.cast::<u8>(), lang_len) };
            String::from_utf8_lossy(lb)
        } else {
            std::borrow::Cow::Borrowed("")
        };
        let ranges = highlight_ranges(lang_str.as_ref(), code_str);
        serde_json::to_string(&ranges).unwrap_or_else(|_| "[]".to_string())
    })
}

/// Free a buffer previously returned by any `scribbly_md_*` C-ABI function.
///
/// # Safety
/// - `ptr` and `len` MUST match an exact unfreed `ScribblyMdResult`.
#[no_mangle]
pub unsafe extern "C" fn scribbly_md_free(ptr: *mut c_char, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: reconstructs the exact `Box<[u8]>` leaked by `ScribblyMdResult::from_string`.
        let slice_ptr = std::ptr::slice_from_raw_parts_mut(ptr.cast::<u8>(), len);
        unsafe {
            drop(Box::from_raw(slice_ptr));
        }
    }));
}

// ============================================================================
// Zero-dependency WebAssembly (`wasm32-unknown-unknown`) exports
// ============================================================================
#[cfg(target_arch = "wasm32")]
mod wasm_abi {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static LAST_OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    #[no_mangle]
    pub extern "C" fn scribbly_md_wasm_alloc(len: usize) -> *mut u8 {
        if len == 0 {
            return std::ptr::null_mut();
        }
        let mut buf = Vec::<u8>::with_capacity(len);
        let ptr = buf.as_mut_ptr();
        std::mem::forget(buf);
        ptr
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_dealloc(ptr: *mut u8, len: usize) {
        if !ptr.is_null() && len > 0 {
            // SAFETY: matches `scribbly_md_wasm_alloc(len)`.
            unsafe {
                drop(Vec::from_raw_parts(ptr, 0, len));
            }
        }
    }

    #[no_mangle]
    pub extern "C" fn scribbly_md_wasm_result_ptr() -> *const u8 {
        LAST_OUT.with(|cell| cell.borrow().as_ptr())
    }

    #[no_mangle]
    pub extern "C" fn scribbly_md_wasm_result_len() -> usize {
        LAST_OUT.with(|cell| cell.borrow().len())
    }

    unsafe fn run_wasm<F>(input_ptr: *const u8, input_len: usize, f: F) -> u32
    where
        F: FnOnce(&str) -> String,
    {
        if input_len == 0 {
            LAST_OUT.with(|c| c.borrow_mut().clear());
            return 0;
        }
        if input_ptr.is_null() {
            return 1;
        }
        if input_len > MAX_INPUT_BYTES {
            return 3;
        }
        // SAFETY: JS wrote `input_len` UTF-8 bytes to `input_ptr`.
        let raw = unsafe { slice::from_raw_parts(input_ptr, input_len) };
        let md = String::from_utf8_lossy(raw);
        let out = f(md.as_ref());
        LAST_OUT.with(|c| *c.borrow_mut() = out.into_bytes());
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_render(
        input_ptr: *const u8,
        input_len: usize,
        opts_ptr: *const u8,
        opts_len: usize,
    ) -> u32 {
        unsafe {
            run_wasm(input_ptr, input_len, |md| {
                let opts = if !opts_ptr.is_null() && opts_len > 0 {
                    let ob = slice::from_raw_parts(opts_ptr, opts_len);
                    serde_json::from_slice::<RenderOptions>(ob).unwrap_or_default()
                } else {
                    RenderOptions::default()
                };
                render_markdown(md, &opts)
            })
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_render_flags(
        input_ptr: *const u8,
        input_len: usize,
        flags: u32,
    ) -> u32 {
        unsafe {
            run_wasm(input_ptr, input_len, |md| {
                let opts = RenderOptions::from_flags(flags);
                render_markdown(md, &opts)
            })
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_plain_text(
        input_ptr: *const u8,
        input_len: usize,
    ) -> u32 {
        unsafe { run_wasm(input_ptr, input_len, extract_plain_text) }
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_toc_json(
        input_ptr: *const u8,
        input_len: usize,
    ) -> u32 {
        unsafe {
            run_wasm(input_ptr, input_len, |md| {
                serde_json::to_string(&extract_toc(md)).unwrap_or_else(|_| "[]".to_string())
            })
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_normalize(
        input_ptr: *const u8,
        input_len: usize,
    ) -> u32 {
        unsafe { run_wasm(input_ptr, input_len, normalize_markdown) }
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_frontmatter_json(
        input_ptr: *const u8,
        input_len: usize,
    ) -> u32 {
        unsafe {
            run_wasm(input_ptr, input_len, |md| {
                serde_json::to_string(&extract_frontmatter(md))
                    .unwrap_or_else(|_| "null".to_string())
            })
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn scribbly_md_wasm_highlight_ranges_json(
        lang_ptr: *const u8,
        lang_len: usize,
        code_ptr: *const u8,
        code_len: usize,
    ) -> u32 {
        unsafe {
            run_wasm(code_ptr, code_len, |code| {
                let lang = if !lang_ptr.is_null() && lang_len > 0 {
                    let lb = slice::from_raw_parts(lang_ptr, lang_len);
                    String::from_utf8_lossy(lb)
                } else {
                    std::borrow::Cow::Borrowed("")
                };
                serde_json::to_string(&highlight_ranges(lang.as_ref(), code))
                    .unwrap_or_else(|_| "[]".to_string())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_default(md: &str) -> String {
        render_markdown(md, &RenderOptions::default())
    }

    fn render_utility(md: &str) -> String {
        let opts = RenderOptions {
            output_style: OutputStyle::Utility,
            ..RenderOptions::chat()
        };
        render_markdown(md, &opts)
    }

    #[test]
    fn gfm_tables_with_and_without_outer_pipes_and_escaped_pipes() {
        let md = "Use `x | y` in prose.\n\nCol A | Col B\n:--- | ---:\na \\| b | `c | d`";
        let html = render_utility(md);
        assert!(html.contains(">x | y<"));
        assert!(!html.contains("x \\| y"));
        assert!(html.contains("<div class=\"scribbly-table-wrap\">"));
        assert!(html.contains("<table class=\"scribbly-table\">"));
        assert!(!html.contains("<table class=\"rounded"));
        assert!(html.contains("scribbly-align-left"));
        assert!(html.contains("scribbly-align-right"));
        assert_eq!(html.matches("<td ").count(), 2);
        assert!(html.contains("a | b"));
        assert!(html.contains("c | d"));
    }

    #[test]
    fn single_pipe_line_does_not_create_false_table() {
        let html = render_default("| just a pipe line |");
        assert!(!html.contains("<table"));
    }

    #[test]
    fn nested_lists_tasklists_and_blockquotes() {
        let md = "- parent\n  - child\n    - grandchild\n\n- [x] done\n- [ ] todo\n\n> outer\n>\n> > inner";
        let html = render_utility(md);
        assert!(html.matches("<ul ").count() >= 3);
        assert!(html.contains("&#10003;"));
        assert!(html.contains("scribbly-task-checked"));
        assert!(html.matches("<blockquote ").count() >= 2);
    }

    #[test]
    fn gfm_alert_callouts_render_asides() {
        let md = concat!(
            "> [!NOTE]\n> Note body.\n\n",
            "> [!TIP]\n> Preload `libscribbly_md.so` for 10x speed.\n\n",
            "> [!IMPORTANT]\n> Key detail.\n\n",
            "> [!WARNING]\n> Check AppArmor.\n\n",
            "> [!CAUTION]\n> Breaking change."
        );
        let util = render_utility(md);
        for (variant, label) in [
            ("note", "Note"),
            ("tip", "Tip"),
            ("important", "Important"),
            ("warning", "Warning"),
            ("caution", "Caution"),
        ] {
            assert!(util.contains(&format!("scribbly-callout scribbly-callout-{variant}")));
            assert!(util.contains(&format!(
                "<div class=\"scribbly-callout-title\">{label}</div>"
            )));
        }

        let sem = render_default(md);
        for (variant, label) in [
            ("note", "Note"),
            ("tip", "Tip"),
            ("important", "Important"),
            ("warning", "Warning"),
            ("caution", "Caution"),
        ] {
            assert!(sem.contains(&format!("markdown-alert markdown-alert-{variant}")));
            assert!(sem.contains(&format!("<p class=\"markdown-alert-title\">{label}</p>")));
        }
    }

    #[test]
    fn bare_url_autolinking_and_trailing_punctuation() {
        let md = "Check https://example.org/forums (and https://example.com/a_(b)). Not `https://code.example.com`.";
        let html = render_default(md);
        assert!(html.contains("href=\"https://example.org/forums\""));
        assert!(html.contains("href=\"https://example.com/a_(b)\""));
        assert!(!html.contains("href=\"https://code.example.com\""));
    }

    #[test]
    fn rich_formatting_inside_spoilers() {
        let md = "Watch out: ||**Rust** wins by *42*|| and ||plain spoiler|| and ||unclosed";
        let util_html = render_utility(md);
        assert_eq!(
            util_html.matches("data-scribbly-spoiler=\"true\"").count(),
            2
        );
        assert!(util_html.contains("<strong class=\"scribbly-strong\">Rust</strong>"));
        assert!(util_html.contains("||unclosed"));

        let sem_html = render_default(md);
        assert_eq!(sem_html.matches("class=\"scribbly-spoiler\"").count(), 2);
        assert!(sem_html.contains("role=\"button\" tabindex=\"0\" aria-expanded=\"false\""));
        assert!(sem_html.contains("<strong>Rust</strong>"));
        assert!(sem_html.contains("||unclosed"));
        assert!(!sem_html.contains("</button>"));

        // Trigger close_dangling_spoiler(): later `||` is inside a link, so opening `||` sees
        // has_later_spoiler_delim=true, then link skips closing it, forcing block-end closure.
        let dangling_sem = render_default("||**bold** [x ||](https://example.org)");
        assert!(dangling_sem.contains("class=\"scribbly-spoiler\""));
        assert!(dangling_sem.contains("</span></p>"));
        assert!(!dangling_sem.contains("</button>"));

        let dangling_util = render_utility("||**bold** [x ||](https://example.org)");
        assert!(dangling_util.contains("data-scribbly-spoiler=\"true\""));
        assert!(dangling_util.contains("</span></button></p>"));
    }

    #[test]
    fn syntax_highlighting_on_fenced_code_blocks() {
        let md = "```rust\n// fast parser\npub fn answer() -> u32 { 42 }\n```\n\n```php\n$x = \"hello\";\n```";
        let html = render_default(md);
        assert!(html.contains("scribbly-hl-com"));
        assert!(html.contains("scribbly-hl-kw"));
        assert!(html.contains("scribbly-hl-fn"));
        assert!(html.contains("scribbly-hl-num"));
        assert!(html.contains("scribbly-hl-attr"));
        assert!(html.contains("scribbly-hl-str"));
    }

    #[test]
    fn headings_and_toc_anchors_match_with_dedup() {
        let md = "# Overview\n\n## Deep Dive\n\n## Overview\n\n### Sub Section";
        let html = render_default(md);
        let toc = extract_toc(md);
        assert_eq!(toc.len(), 4);
        assert_eq!(toc[0].id, "overview");
        assert_eq!(toc[1].id, "deep-dive");
        assert_eq!(toc[2].id, "overview-2");
        assert_eq!(toc[3].id, "sub-section");
        for entry in &toc {
            assert!(html.contains(&format!("id=\"{}\"", entry.id)));
        }
    }

    #[test]
    fn plain_text_strips_markup_urls_and_code_blocks_for_tts() {
        let md = "# Hello **World** :fire:\n\nCheck [Example](https://example.org) or https://example.com/raw.\n\n||Secret plot||\n\n```rust\nfn hidden() {}\n```";
        let plain = extract_plain_text(md);
        assert!(plain.contains("Hello World 🔥"));
        assert!(plain.contains("Check Example"));
        assert!(plain.contains("Secret plot"));
        assert!(!plain.contains("**"));
        assert!(!plain.contains("https://"));
        assert!(!plain.contains("fn hidden"));
    }

    #[test]
    fn normalize_repairs_ocr_tables_headings_and_unclosed_fences() {
        let raw = "\u{feff}##Summary\r\n\r\n\r\n\r\nCol A | Col B\r\n=== | ---:\r\nVal 1 | Val 2 | Extra\r\n\r\n```rust\nlet x = 1;";
        let norm = normalize_markdown(raw);
        assert!(norm.starts_with("## Summary\n\n"));
        assert!(norm.contains("| Col A | Col B |  |"));
        assert!(norm.contains("| --- | ---: | --- |"));
        assert!(norm.contains("| Val 1 | Val 2 | Extra |"));
        assert!(norm.ends_with("\n```"));
    }

    #[test]
    fn heading_aware_rag_chunking() {
        let md =
            "# Guide\n\nIntro text.\n\n## Install\n\nRun deploy.\n\n### Verify\n\nCheck health.";
        let chunks = chunk_markdown(md, 1000);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].heading_path, vec!["Guide"]);
        assert_eq!(chunks[1].heading_path, vec!["Guide", "Install"]);
        assert_eq!(chunks[2].heading_path, vec!["Guide", "Install", "Verify"]);
        assert_eq!(chunks[2].heading_id.as_deref(), Some("verify"));
    }

    #[test]
    fn code_blocks_cpp_tilde_and_mermaid() {
        let md = "```c++\nint x = 1;\n```\n\n~~~rust\nfn main() {}\n~~~\n\n```mermaid\nflowchart LR\nA-->B\n```";
        let html = render_utility(md);
        assert_eq!(html.matches("class=\"scribbly-code\"").count(), 2);
        assert!(html.contains("language-cpp"));
        assert!(html.contains(">c++<"));
        assert!(html.contains("<pre class=\"mermaid\">flowchart LR\nA--&gt;B</pre>"));
    }

    #[test]
    fn spoilers_emoji_and_mentions_skip_code() {
        let mut opts = RenderOptions {
            output_style: OutputStyle::Utility,
            ..RenderOptions::chat()
        };
        opts.mentions.insert(
            "alice".to_string(),
            MentionTarget {
                username: "Alice".to_string(),
                href: "/profile?username=Alice".to_string(),
            },
        );
        let md = "Hi @Alice :fire: ||secret :heart_eyes:|| and `@Alice :fire: ||nope||`";
        let html = render_markdown(md, &opts);
        assert_eq!(html.matches("data-scribbly-mention=\"Alice\"").count(), 1);
        assert!(html.contains("🔥"));
        assert!(html.contains("😍"));
        assert!(html.contains("data-scribbly-spoiler=\"true\""));
        assert!(html.contains("@Alice :fire: ||nope||"));
    }

    #[test]
    fn embeds_and_local_images_with_titles() {
        let md = concat!(
            "![Chart](/uploads/42.png \"Q4 Chart\")\n\n",
            "![Bad traversal](/uploads/../secret.png)\n\n",
            "![Bad proto](//evil.example/a.png)\n\n",
            "![Bad slash](/uploads/foo\\bar.png)\n\n",
            "![Wrong prefix](/other/42.png)\n\n",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ\n\n",
            "https://x.com/example/status/1800000000000000001\n\n",
            "[Custom](action:do_thing:7)"
        );
        let util_opts = RenderOptions {
            output_style: OutputStyle::Utility,
            allow_local_images: true,
            local_image_prefixes: vec!["/uploads/".to_string()],
            ..RenderOptions::chat()
        };
        let html = render_markdown(md, &util_opts);
        assert!(html.contains("<figure class=\"scribbly-figure\"><a href=\"/uploads/42.png\" class=\"scribbly-image-link\" data-scribbly-lightbox-src=\"/uploads/42.png\" data-scribbly-lightbox-alt=\"Chart\""));
        assert!(html.contains("title=\"Q4 Chart\""));
        assert!(!html.contains("secret.png"));
        assert!(!html.contains("evil.example"));
        assert!(!html.contains("foo\\bar.png"));
        assert!(!html.contains("/other/42.png"));
        assert!(html.contains("data-scribbly-youtube=\"dQw4w9WgXcQ\""));
        assert!(html.contains("data-scribbly-x=\"true\""));
        assert!(!html.contains("href=\"action:"));
        // Verify zero CSS-framework utility class residue
        assert!(!html.contains("rounded-3xl"));
        assert!(!html.contains("class=\"ui-"));

        let sem_opts = RenderOptions {
            output_style: OutputStyle::Semantic,
            auto_embeds: true,
            allow_local_images: true,
            local_image_prefixes: vec!["/uploads/".to_string()],
            ..RenderOptions::default()
        };
        let sem_html = render_markdown(
            "![Chart](/uploads/42.png \"Q4 Chart\")\n\n![Blocked](/other/pic.png)\n\nhttps://www.youtube.com/watch?v=dQw4w9WgXcQ",
            &sem_opts,
        );
        assert!(sem_html.contains(
            "<img src=\"/uploads/42.png\" alt=\"Chart\" title=\"Q4 Chart\" loading=\"lazy\">"
        ));
        assert!(sem_html.contains("<figure class=\"scribbly-embed scribbly-embed-youtube\" data-scribbly-youtube=\"dQw4w9WgXcQ\"><iframe "));
        assert!(!sem_html.contains("scribbly-embed-frame"));
        assert!(!sem_html.contains("/other/pic.png"));

        let ext_opts = RenderOptions {
            allow_external_images: true,
            ..RenderOptions::default()
        };
        let ext_html = render_markdown(
            "![Logo](https://cdn.example.org/logo.png \"Logo Title\")",
            &ext_opts,
        );
        assert!(ext_html.contains("<img src=\"https://cdn.example.org/logo.png\" alt=\"Logo\" title=\"Logo Title\" loading=\"lazy\">"));
    }

    #[test]
    fn defaults_presets_and_inline_toggles() {
        assert_eq!(OutputStyle::default(), OutputStyle::Semantic);
        let def = RenderOptions::default();
        assert_eq!(def.output_style, OutputStyle::Semantic);
        assert!(!def.soft_breaks);
        assert!(!def.auto_embeds);
        assert!(def.autolink_urls);
        assert!(def.syntax_highlight);
        assert!(def.heading_ids);
        assert!(!def.allow_external_images);
        assert!(!def.allow_local_images);
        assert!(!def.smart_punctuation);
        assert!(def.frontmatter);
        assert!(!def.math);
        assert!(!def.definition_lists);
        assert!(!def.sub_sup);
        assert!(!def.wikilinks);
        assert!(def.spoilers);
        assert!(def.emoji_shortcodes);

        let chat = RenderOptions::chat();
        assert!(chat.soft_breaks);
        assert!(chat.auto_embeds);
        assert!(chat.spoilers);
        assert!(chat.emoji_shortcodes);

        let strict = RenderOptions::strict_gfm();
        assert_eq!(strict.output_style, OutputStyle::Semantic);
        assert!(!strict.soft_breaks);
        assert!(!strict.auto_embeds);
        assert!(!strict.autolink_urls);
        assert!(!strict.syntax_highlight);
        assert!(!strict.heading_ids);
        assert!(!strict.frontmatter);
        assert!(!strict.spoilers);
        assert!(!strict.emoji_shortcodes);

        let no_inline = render_markdown("||secret|| and :fire: and https://example.org", &strict);
        assert!(no_inline.contains("||secret||"));
        assert!(no_inline.contains(":fire:"));
        assert!(!no_inline.contains("href=\"https://example.org\""));

        let no_spoilers = RenderOptions {
            spoilers: false,
            emoji_shortcodes: true,
            ..RenderOptions::default()
        };
        let html_ns = render_markdown("||secret|| :fire:", &no_spoilers);
        assert!(html_ns.contains("||secret||"));
        assert!(html_ns.contains("🔥"));

        let no_emoji = RenderOptions {
            spoilers: true,
            emoji_shortcodes: false,
            ..RenderOptions::default()
        };
        let html_ne = render_markdown("||secret|| :fire:", &no_emoji);
        assert!(html_ne.contains("class=\"scribbly-spoiler\""));
        assert!(html_ne.contains(":fire:"));
    }

    #[test]
    fn xss_and_placeholder_spoof_blocked() {
        let md = "<script>alert(1)</script>\n\n[click](javascript:alert(1))\n\n<img src=x onerror=alert(1)>\n\n```js\nconst X = 1;\n```\n\nBLOCKCODEPLACEHOLDERID0";
        let html = render_default(md);
        let lower = html.to_ascii_lowercase();
        assert!(!lower.contains("<script"));
        assert!(!lower.contains("javascript:"));
        assert!(!lower.contains("<img "));
        assert!(html.contains("BLOCKCODEPLACEHOLDERID0"));
    }

    #[test]
    fn c_abi_all_entrypoints_and_size_guard() {
        assert_eq!(scribbly_md_abi_version(), 5);
        let input = "# Title\n\n**Hello** :rocket:";
        unsafe {
            let res = scribbly_md_render(
                input.as_ptr().cast::<c_char>(),
                input.len(),
                std::ptr::null(),
                0,
            );
            assert_eq!(res.err, 0);
            let out =
                std::str::from_utf8(slice::from_raw_parts(res.ptr.cast::<u8>(), res.len)).unwrap();
            assert!(out.contains("id=\"title\""));
            assert!(out.contains("🚀"));
            scribbly_md_free(res.ptr, res.len);

            let pt = scribbly_md_plain_text(input.as_ptr().cast::<c_char>(), input.len());
            assert_eq!(pt.err, 0);
            let pt_str =
                std::str::from_utf8(slice::from_raw_parts(pt.ptr.cast::<u8>(), pt.len)).unwrap();
            assert!(pt_str.contains("Hello 🚀"));
            scribbly_md_free(pt.ptr, pt.len);

            let toc = scribbly_md_toc_json(input.as_ptr().cast::<c_char>(), input.len());
            assert_eq!(toc.err, 0);
            let toc_str =
                std::str::from_utf8(slice::from_raw_parts(toc.ptr.cast::<u8>(), toc.len)).unwrap();
            assert!(toc_str.contains("\"id\":\"title\""));
            scribbly_md_free(toc.ptr, toc.len);

            let too_big = scribbly_md_render(
                input.as_ptr().cast::<c_char>(),
                MAX_INPUT_BYTES + 1,
                std::ptr::null(),
                0,
            );
            assert_eq!(too_big.err, 3);

            let fm_doc = "---\ntitle: Hello\n---\n\n# Body";
            let fm = scribbly_md_frontmatter_json(fm_doc.as_ptr().cast::<c_char>(), fm_doc.len());
            assert_eq!(fm.err, 0);
            let fm_str =
                std::str::from_utf8(slice::from_raw_parts(fm.ptr.cast::<u8>(), fm.len)).unwrap();
            assert!(fm_str.contains("\"format\":\"yaml\""));
            assert!(fm_str.contains("title: Hello"));
            scribbly_md_free(fm.ptr, fm.len);
        }
    }

    #[test]
    fn semantic_mode_frontmatter_math_wikilinks_and_anchors() {
        let md = concat!(
            "---\n",
            "title: Spec\n",
            "---\n\n",
            "# Intro\n\n",
            "Jump to [Details](#details) or [[Getting Started|Start Here]].\n\n",
            "Inline math $a^2 + b^2 = c^2$ and ~sub~ and ^sup^.\n\n",
            "$$\n\\sum_{i=1}^n i\n$$\n\n",
            "Term\n: Definition body\n\n",
            "```rust\nlet x = 1;\n```\n"
        );
        let opts = RenderOptions {
            output_style: OutputStyle::Semantic,
            soft_breaks: false,
            math: true,
            definition_lists: true,
            sub_sup: true,
            wikilinks: true,
            ..Default::default()
        };
        let fm = extract_frontmatter(md).expect("yaml frontmatter");
        assert_eq!(fm.format, "yaml");
        assert!(fm.raw.contains("title: Spec"));

        let html = render_markdown(md, &opts);
        assert!(!html.contains("title: Spec"));
        assert!(html.contains("<h1 id=\"intro\">Intro</h1>"));
        assert!(html.contains("<a href=\"#details\">Details</a>"));
        assert!(html.contains("<a href=\"getting-started\" class=\"wikilink\">Start Here</a>"));
        assert!(html.contains("<span class=\"math math-inline\">a^2 + b^2 = c^2</span>"));
        assert!(html.contains("<div class=\"math math-display\">"));
        assert!(html.contains("<sub>sub</sub>"));
        assert!(html.contains("<sup>sup</sup>"));
        assert!(
            html.contains("<dl>")
                && html.contains("<dt>Term</dt>")
                && html.contains("<dd>Definition body</dd>")
        );
        assert!(html.contains("<pre><code class=\"language-rust\">"));
        assert!(!html.contains("scribbly-code"));
    }

    #[cfg(target_os = "linux")]
    fn process_cpu_time_ms() -> Option<u64> {
        let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
        let after_comm = &stat[stat.rfind(')')? + 2..];
        let mut fields = after_comm.split_whitespace();
        // Fields 14 (utime) and 15 (stime) in /proc/self/stat are indices 11 and 12 after comm.
        let utime: u64 = fields.nth(11)?.parse().ok()?;
        let stime: u64 = fields.next()?.parse().ok()?;
        // Linux USER_HZ is 100 ticks/sec (10 ms/tick).
        Some((utime + stime) * 10)
    }

    #[cfg(not(target_os = "linux"))]
    fn process_cpu_time_ms() -> Option<u64> {
        None
    }

    #[test]
    fn adversarial_linear_time_dos_immunity() {
        let mut payload = String::with_capacity(60_000);
        for _ in 0..4_000 {
            payload.push_str("*a* ");
        }
        payload.push_str("\n\n");
        for _ in 0..10_000 {
            payload.push_str("[[");
        }
        payload.push_str("\n\n");
        for _ in 0..10_000 {
            payload.push_str("||");
        }
        let opts = RenderOptions {
            output_style: OutputStyle::Semantic,
            wikilinks: true,
            ..Default::default()
        };
        let cpu0 = process_cpu_time_ms();
        let t0 = std::time::Instant::now();
        let html = render_markdown(&payload, &opts);
        let elapsed_ms = match (cpu0, process_cpu_time_ms()) {
            (Some(start), Some(end)) => end.saturating_sub(start),
            _ => t0.elapsed().as_millis() as u64,
        };
        assert!(!html.is_empty());
        assert!(
            elapsed_ms < 250,
            "adversarial input took too long: {elapsed_ms}ms CPU/wall"
        );
    }

    #[test]
    fn rag_chunking_repeats_table_headers_and_prepends_breadcrumbs() {
        let mut md = String::from("# Finance\n\n## Q4 Report\n\n| Item | Value |\n| --- | --- |\n");
        for i in 0..25 {
            md.push_str(&format!("| Row number {i:02} description | ${i}00.00 |\n"));
        }
        let chunks = chunk_markdown(&md, 300);
        let table_chunks: Vec<_> = chunks
            .iter()
            .filter(|c| c.heading_id.as_deref() == Some("q4-report"))
            .collect();
        assert!(
            table_chunks.len() >= 2,
            "expected table to split into >=2 chunks"
        );
        for ch in table_chunks {
            assert!(
                ch.markdown.contains("| Item | Value |\n| --- | --- |"),
                "every split table chunk must repeat header + delimiter"
            );
            assert!(
                ch.plain_text.starts_with("Finance > Q4 Report"),
                "plain_text must prepend heading breadcrumb"
            );
        }
    }

    #[test]
    fn ocr_normalizer_expands_ligatures_nbsp_and_dehyphenates() {
        let raw = "The\u{00a0}ef\u{fb01}cient\u{200b} docu-\nment \u{fb02}ows cleanly.\n\n```rust\nlet x = \"docu-\nment\";\n```";
        let norm = normalize_markdown(raw);
        assert!(norm.contains("The efficient document flows cleanly."));
        // Code blocks must remain verbatim
        assert!(norm.contains("\"docu-\nment\""));
    }

    #[test]
    fn highlight_ranges_and_flags_c_abi() {
        let code = "pub fn add(a: i32) -> i32 { 42 }";
        let ranges = highlight_ranges("rust", code);
        assert!(ranges
            .iter()
            .any(|r| r.kind == "kw" && &code[r.start..r.end] == "pub"));
        assert!(ranges
            .iter()
            .any(|r| r.kind == "fn" && &code[r.start..r.end] == "add"));
        assert!(ranges
            .iter()
            .any(|r| r.kind == "num" && &code[r.start..r.end] == "42"));

        let md = "# Fast\n\n$x^2$";
        let flags = SCRIBBLY_FLAG_HEADING_IDS | SCRIBBLY_FLAG_MATH;
        unsafe {
            let res = scribbly_md_render_flags(md.as_ptr().cast::<c_char>(), md.len(), flags);
            assert_eq!(res.err, 0);
            let out =
                std::str::from_utf8(slice::from_raw_parts(res.ptr.cast::<u8>(), res.len)).unwrap();
            assert!(out.contains("<h1 id=\"fast\">Fast</h1>"));
            assert!(out.contains("<span class=\"math math-inline\">x^2</span>"));
            scribbly_md_free(res.ptr, res.len);
        }

        let util_md = "![Local](/pic.png \"Cap\")\n\n||hide|| :rocket:";
        let util_flags = SCRIBBLY_FLAG_UTILITY
            | SCRIBBLY_FLAG_ALLOW_LOCAL_IMAGES
            | SCRIBBLY_FLAG_SPOILERS
            | SCRIBBLY_FLAG_EMOJI_SHORTCODES;
        unsafe {
            let res = scribbly_md_render_flags(
                util_md.as_ptr().cast::<c_char>(),
                util_md.len(),
                util_flags,
            );
            assert_eq!(res.err, 0);
            let out =
                std::str::from_utf8(slice::from_raw_parts(res.ptr.cast::<u8>(), res.len)).unwrap();
            assert!(out.contains("data-scribbly-lightbox-src=\"/pic.png\""));
            assert!(out.contains("title=\"Cap\""));
            assert!(out.contains("data-scribbly-spoiler=\"true\""));
            assert!(out.contains("🚀"));
            scribbly_md_free(res.ptr, res.len);
        }
    }

    #[test]
    fn class_overrides_apply_in_both_modes_and_escape_attributes() {
        let mut overrides = HashMap::new();
        overrides.insert("h1".to_string(), "ds-title".to_string());
        overrides.insert("p".to_string(), "ds-body".to_string());
        overrides.insert("link".to_string(), "ds-link".to_string());
        overrides.insert("code_inline".to_string(), "ds-code".to_string());
        overrides.insert("callout_warning".to_string(), "ds-warn".to_string());
        overrides.insert("callout_title".to_string(), "ds-warn-title".to_string());
        overrides.insert("spoiler".to_string(), "ds-spoiler".to_string());
        overrides.insert("embed_youtube".to_string(), "ds-yt".to_string());
        overrides.insert("blockquote".to_string(), "".to_string());

        let md = "# Title\n\nText with `code`, [site](https://example.com), ||secret||.\n\n> [!WARNING]\n> Watch out.\n\n> Plain quote.\n\nhttps://youtu.be/dQw4w9WgXcQ\n";

        // 1. Semantic mode: overrides add custom classes cleanly
        let sem_opts = RenderOptions {
            auto_embeds: true,
            class_overrides: overrides.clone(),
            ..Default::default()
        };
        let sem_html = render_markdown(md, &sem_opts);
        assert!(sem_html.contains("<h1 id=\"title\" class=\"ds-title\">Title</h1>"));
        assert!(sem_html.contains("<p class=\"ds-body\">"));
        assert!(sem_html.contains("<code class=\"ds-code\">code</code>"));
        assert!(sem_html.contains("class=\"ds-link\""));
        assert!(sem_html.contains("<span class=\"ds-spoiler\""));
        assert!(
            sem_html.contains("<aside class=\"ds-warn\"><p class=\"ds-warn-title\">Warning</p>")
        );
        assert!(sem_html.contains("<figure class=\"ds-yt\" data-scribbly-youtube=\"dQw4w9WgXcQ\">"));

        // 2. Utility mode: overrides replace defaults, and empty string suppresses class
        let util_opts = RenderOptions {
            output_style: OutputStyle::Utility,
            auto_embeds: true,
            class_overrides: overrides,
            ..Default::default()
        };
        let util_html = render_markdown(md, &util_opts);
        assert!(util_html.contains("<h1 id=\"title\" class=\"ds-title\">Title</h1>"));
        assert!(
            util_html.contains("<blockquote>\n"),
            "empty override should strip blockquote class"
        );
        assert!(!util_html.contains("scribbly-blockquote"));
        assert!(util_html.contains("class=\"ds-spoiler\" data-scribbly-spoiler=\"true\""));

        // 3. Attribute-escape XSS defense + JSON C-ABI path
        let json_opts = r#"{"class_overrides":{"h1":"ok\" onclick=\"alert(1)"}}"#;
        let xss_md = "# Hi";
        // SAFETY: `xss_md` and `json_opts` are valid UTF-8 byte slices for the duration of the
        // call, and `res` is freed immediately after reading `res.ptr..res.ptr + res.len`.
        unsafe {
            let res = scribbly_md_render(
                xss_md.as_ptr().cast::<c_char>(),
                xss_md.len(),
                json_opts.as_ptr().cast::<c_char>(),
                json_opts.len(),
            );
            assert_eq!(res.err, 0);
            let out =
                std::str::from_utf8(slice::from_raw_parts(res.ptr.cast::<u8>(), res.len)).unwrap();
            assert!(out.contains("class=\"ok&quot; onclick=&quot;alert(1)\""));
            assert!(!out.contains("onclick=\"alert"));
            scribbly_md_free(res.ptr, res.len);
        }
    }
}
