# Changelog

All notable changes to `scribbly-md` are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased
### Added
- **Agent-readable CLI output (`--ai`, `--top <N>`, `inspect`):** Added compact `@scribbly-md` scalar headers and schema-once TSV tables (`#frontmatter[shown/total]`, `#headings[shown/total]`, `#links[shown/total]`, `#chunks[shown/total]`, `#plain[shown/total]`) with single-line control/ANSI sanitization, 60/40 middle-truncation, `> omitted=N` receipts, and single-line `!err scribbly-md:` stderr errors. Added an `inspect` subcommand (human, `--json`, and `--ai`) and wired `--ai` across `inspect`, `toc`, `frontmatter`, `chunks`, `plain`, `normalize`, and top-level `scribbly-md --ai [FILE]`, while keeping default Markdown-to-HTML streaming and JSON subcommand outputs unchanged. Kept all `--ai` CLI formatting in the binary crate (`src/cli_ai.rs`, `#![forbid(unsafe_code)]`) with zero new dependencies and zero `.so`/`.wasm` size impact.

## [0.6.0] - 2026-12-30
### Breaking
- **Self-contained `.scribbly-*` Utility markup & `data-scribbly-*` hooks:** Replaced all framework-specific utility classes (`bg-surface-*`, `text-accent`, `rounded-3xl`, etc.), legacy `.ui-*` classes, `--color-*` CSS variables, and generic `data-*` hooks across `OutputStyle::Utility`, mentions, and embeds with standalone `.scribbly-*` classes, `--scribbly-*` custom properties in `css/scribbly-prose.css`, and `data-scribbly-*` attributes (`data-scribbly-spoiler`, `data-scribbly-copy`, `data-scribbly-lightbox-src`, `data-scribbly-lightbox-alt`, `data-scribbly-youtube`, `data-scribbly-x`, `data-scribbly-mention`). C-ABI stays at `SCRIBBLY_MD_ABI_VERSION = 5`.
- **Exact GitHub GFM Alert classes in Semantic mode:** Mapped `[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, and `[!CAUTION]` to exact `.markdown-alert-{note,tip,important,warning,caution}` classes (previously collapsed `note`/`important` into `info` and `caution` into `danger`), with matching `.scribbly-callout-{note,tip,important,warning,caution}` in Utility mode.
- **Framework-free Semantic embeds & mentions:** Standalone YouTube/X embeds in `Semantic` mode emit clean `<figure class="scribbly-embed scribbly-embed-youtube|x">` with no wrapper div or utility classes; `@mentions` emit `<a class="scribbly-mention" data-scribbly-mention="...">` using `push_escaped_href()`.

### Added
- **Per-tag custom CSS class overrides (`RenderOptions::class_overrides`):** Optional `HashMap<String, String>` across Rust, JSON C-ABI, PHP FFI, and WASM supporting 37 element slots (`h1`..`h6`, `p`, `blockquote`, `callout`, `callout_note`..`callout_caution`, `callout_title`, `callout_body`, `code_inline`, `code_block`, `code_header`, `code_pre`, `table_wrap`, `table`, `thead_row`, `tr`, `th`, `td`, `link`, `wikilink`, `mention`, `spoiler`, `list_ul`, `list_ol`, `list_item`, `task_item`, `em`, `strong`, `del`, `hr`, `footnote_ref`, `footnote_def`, `figure`, `image`, `embed_youtube`, `embed_x`). Zero-cost fast path when empty; HTML-attribute-escaped via `push_escaped()`; empty string `""` suppresses default classes.
- **Automated Linux + WebAssembly release workflow & root `composer.json`:** Added tag-triggered `.github/workflows/release.yml` building `amd64`/`arm64` `.deb`/`.rpm` via `nfpm`, baseline + `+simd128` `wasm32` archive, and `SHA256SUMS`; added repository-root `composer.json` for direct Packagist indexing (excluded from crates.io tarball).

### Performance
- **Quarantined runtime-dispatched SIMD leaf (`src/simd.rs`):** Added zero-`SIGILL` `OnceLock` runtime dispatch for `AVX2`, `SSSE3`/`SSE2`, `aarch64` `NEON`, `wasm32` `simd128`, and zero-unsafe 64-bit `SWAR` kernels while enforcing `#[forbid(unsafe_code)]` on all 8 upper modules. Removed direct `memchr` crate dependency (now 3 crate deps total) and added `[profile.release-dist]` fat-LTO profile.
- **Single-pass SIMD hot paths & zero-alloc streaming:** Vectorized HTML/href escaping (two-table nibble LUT), invisible Unicode lead-byte stripping (`0xE2`/`0xF3`), inline trigger jumping (`DocInlineHints`), OCR normalization, plain-text extraction (`PlainWriter`), and UTF-8 char counting (fixing quadratic `.chars().count()` in chunk/table splitting). Added a 256-entry lexer jump table, safe-token fast path, length-bucketed keyword/emoji dispatch, reusable renderer scratch buffers, and hoisted PHP `FLAG_MAP` constant.
- **Uncontended `v0.6.0` benchmark refresh (`BENCHMARKS.md`):** Measured on an idle `x86_64` AVX2 host: **135.2 MiB/s** (68.5 ms on 9.27 MiB, 57.9 MiB RSS; **11.2x faster** and **3.5x less RAM** than `comrak` with `syntect`), and **165.8 MiB/s** / **1.75 us `p50`** inside PHP 8.5 FFI (**16.4x to 17.5x faster** than `Parsedown 1.8.0`).

### Fixed
- **Repo hygiene & docs:** Removed remaining internal-app doc comments from `src/embeds.rs` and `src/renderer.rs`, updated URL percent-encoding docs to cite CommonMark / RFC 3986, updated `SECURITY.md` unsafe scope for `src/simd.rs`, and added `.zing-lib.toml` to `.gitignore`.

## [0.5.0] - 2026-12-28
### Breaking
- **C-ABI v5 (`SCRIBBLY_MD_ABI_VERSION = 5`):** Flipped bit 0 from `SCRIBBLY_FLAG_SEMANTIC` to `SCRIBBLY_FLAG_UTILITY` so clean Semantic HTML5 is the default everywhere (`OutputStyle::default()` is `Semantic`). Added `SCRIBBLY_FLAG_ALLOW_LOCAL_IMAGES` (`1 << 13`), `SCRIBBLY_FLAG_SPOILERS` (`1 << 14`), and `SCRIBBLY_FLAG_EMOJI_SHORTCODES` (`1 << 15`).
- **Clean Practical GFM + Docs defaults (`RenderOptions::default()`):** `output_style: Semantic`, `soft_breaks: false`, `auto_embeds: false`, `autolink_urls: true`, `syntax_highlight: true`, `heading_ids: true`, `frontmatter: true`, `spoilers: true`, `emoji_shortcodes: true`, `allow_local_images: false`, `allow_external_images: false`. Added `RenderOptions::chat()` and `RenderOptions::strict_gfm()` presets.
- **Removed app-specific residue:** Deleted internal action-button link parsing/rendering, inline action SVGs, and hardcoded attachment path matching. Replaced with generic `allow_local_images` and `local_image_prefixes`.
- **CLI flag defaults (`src/main.rs`):** Added `--embeds`, `--local-images`, `--no-spoilers`, and `--no-emoji` to match the new defaults (`--no-embeds` remains accepted).

### Added
- **Prefix-restricted local images (`is_safe_local_image_url`):** Allows root-relative `/...` image paths when `allow_local_images` is enabled (rejecting `//`, `..` path segments, backslashes, and ASCII control chars), optionally constrained by `local_image_prefixes`. Emits clean `<img loading="lazy">` in Semantic mode and `<figure>` lightbox markup in Utility mode.
- **Spoilers & emoji shortcodes toggles:** Gated `||spoiler||` (`opts.spoilers`) and `:emoji:` (`opts.emoji_shortcodes`) including `memchr` fast-path skipping. Semantic mode emits `<span class="scribbly-spoiler" role="button" tabindex="0" aria-expanded="false">...</span>`; Utility mode keeps `.ui-spoiler` buttons.
- **Reference Utility CSS (`css/scribbly-prose.css`):** Framework-free WCAG-AA light and dark custom properties plus styles for `.ui-prose-callout*`, `.ui-spoiler`, `.scribbly-spoiler`, `.code-block-container`, `.ui-youtube-embed`, and `.ui-x-embed`.
- **Packaging metadata:** Added crates.io metadata and `exclude` rules to `Cargo.toml` (clean 33-entry package list) and Packagist metadata (`homepage`, `keywords`, `authors`, `support`) to `bindings/php/composer.json`.
- **WASM flag constants (`bindings/wasm/scribbly-md.js`):** Exported `ABI_VERSION = 5` and frozen `FLAGS` bitmask constants alongside `loadScribblyMd`.

### Fixed
- **Preserved `<img title="...">` attributes:** Stored `title` on `ActiveImage` and emitted escaped `title="..."` across Semantic images, Utility external images, and Utility local-image figures. Official `spec.txt` audit `delta_img_title_omitted` dropped from `9` to `0` (`delta_safe_link_or_lazy_img_attrs=25`, `discrepancy=0`).
- **PHP FFI JSON fallback & docblock (`bindings/php/src/Markdown.php`):** Fixed stale `SCRIBBLY_MD_ABI_VERSION` docblock to `5` and fall back to JSON `scribbly_md_render` whenever `mentions`, `image_host_allowlist`, or `local_image_prefixes` is non-empty. Expanded `bindings/php/tests/smoke.php` to 14 assertions.
- **CPU-time DoS test (`adversarial_linear_time_dos_immunity`):** Measures Linux process CPU time via `/proc/self/stat` (fields 14+15) with a wall-time fallback on non-Linux hosts so concurrent load spikes do not flake debug test runs.

### Docs
- Synced `README.md`, `INSTALL.md`, `BENCHMARKS.md`, `SECURITY.md`, `TODO.md`, and `bindings/php/README.md` to `v0.5.0` (ABI v5, 36 passed + 1 ignored Rust tests, 14 PHP smoke assertions, exact `v0.5.0` spec audit breakdown, `901 KiB` CLI / `965 KiB` `.so`).

## [0.4.2] - 2026-12-28
### Fixed
- **Angle-bracket email autolinks (`LinkType::Email` in `src/renderer.rs`):** Prepends `mailto:` before `is_safe_url()` and `push_escaped_href()` for `LinkType::Email` links (matching `pulldown-cmark`'s HTML renderer and skipping draft-action parsing), fixing `<user@example.org>` autolinks (CommonMark `spec.txt` examples `#612` and `#613`).
- **Accurate sub-split RAG chunk byte spans (`src/extract.rs`):** `chunk_markdown()` now tracks `SourceBlock` UTF-8 `start_byte` and `end_byte` offsets within the trimmed input for sub-split chunks (and body-row spans for split GFM tables whose headers are repeated synthetically) instead of inheriting the parent section's full span. Added 2 unit tests verifying distinct, monotonically increasing spans.
- **Consistent URL and spoiler text escaping (`src/inline.rs`):** Switched bare URL autolinks and wikilink `href` attributes to `push_escaped_href()`, switched spoiler plain-text segments to `push_escaped_text()`, and rewrote the `memchr2(b'|', b':', bytes)` comment accurately (removed the unverified percentage claim).

### Changed
- **Direct `HighlightSink` architecture (`src/highlight.rs`):** Refactored all 11 syntax-highlighting language families around `HighlightSink` (`push_plain`, `push_token`). `HtmlSink` writes HTML spans directly and `RangeSink` emits `Vec<HighlightRange>` directly with zero intermediate HTML `String` allocation or re-parsing. Added 2 unit tests covering `&`, `<`, `>`, `"`, `'`, and multi-byte UTF-8 offsets across all 11 families.

### Added
- **WASM `highlightRanges()` export (`src/lib.rs`, `bindings/wasm/scribbly-md.js`):** Added `scribbly_md_wasm_highlight_ranges_json` under `wasm_abi` and JS wrapper `highlightRanges(lang, code)` (reusing the persistent scratch buffer for `code` and allocating/freeing `lang`). `SCRIBBLY_MD_ABI_VERSION` remains `4`.
- **Clean-room conformance suite & `#[ignore]` official spec audit (`tests/spec_conformance.rs`):** Expanded always-on clean-room tests (10 passing, bringing total Rust tests to 35 passed + 1 ignored) and added `official_spec_txt_audit` without committing CC-BY-SA spec fixtures. Verified 0 discrepancies on `spec.txt` (672 examples: 360 exact matches, 312 categorized deltas/omissions) and `extensions.txt` (30 examples: 4 exact matches, 26 categorized deltas).
- **GitHub Actions CI (`.github/workflows/ci.yml`):** Added `rust` job (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, `cargo check --lib --target wasm32-unknown-unknown`) and `php-ffi` matrix (PHP 8.3 and 8.4) running `bindings/php/tests/smoke.php`.

### Docs
- Re-ran single-session v0.4.2 benchmarks across 1 MiB, 10 MiB, and PHP 8.5 (`BENCHMARKS.md`, `README.md`) with exact binary sizes (901 KiB CLI, 965 KiB `.so`), exact competitor versions (including `Parsedown 1.8.0`), and explicit disclosure of host load average (`39.06` to `30.05` on 4 cores).
- Updated `SECURITY.md` and `TODO.md` with the spec audit security counts, `<img>` `title` omission, and CI status.

## [0.4.1] - 2026-12-28
### Security
- **Invisible Unicode Smuggling Defense:** Automatically strips Unicode Tag block (`U+E0000..=U+E007F`) and Bidi override/isolate controls (`U+202A..=U+202E`, `U+2066..=U+2069`) in `render_markdown()` and `normalize_markdown()` with a zero-allocation ASCII fast path.
- **Zero-Click Image Exfiltration Guard (`image_host_allowlist`):** Optional host allowlist in `RenderOptions` (exact host or `.domain` suffix, rejecting `user@host` authority spoofing) for AI chat UIs that allow external images only from trusted CDNs.
- **CommonMark `HREF_SAFE` Percent-Encoding:** Escapes spaces and unsafe bytes in rendered `href` and `src` attributes (`push_escaped_href`).

### Added
- **Incremental RAG Chunk Metadata:** Added deterministic 64-bit FNV-1a `content_hash` and `start_byte` / `end_byte` section offsets to `MarkdownChunk` for incremental vector re-indexing and source span highlighting.
- **CommonMark 0.31.2, GFM 0.29 & AI Security Conformance Suite:** Added `tests/spec_conformance.rs` (5 integration test groups, bringing total Rust tests to 26).

### Fixed
- **Tight list item event ordering (`EventStream::pull_coalesced`):** Separated `pending` lookbehind from `lookahead` in `src/renderer.rs` so peeking after `Start(Tag::Item)` never reorders `End(TagEnd::Item)` ahead of tight list item text (caught by the new CommonMark conformance suite).

### Changed
- **SIMD Attribute Escaping Fast Path:** Added `memchr3` + `memchr2` pre-scan to `push_escaped()` so clean HTML attributes copy in one bulk `memcpy`.

## [0.4.0] - 2026-12-26
### Security
- **Strict O(n) Algorithmic DoS Hardening:** Eliminated quadratic lookahead in `render_inline_slice` (single reverse pass for cross-event `||spoiler||` tracking) and added short-circuit guards for unclosed `||` and `[[` delimiters in `src/inline.rs`. Locked with an adversarial 60 KB DoS unit test (`adversarial_linear_time_dos_immunity`).

### Added
- **Zero-JSON Bitmask C-ABI Fast Path (`scribbly_md_render_flags`, ABI v4):** Packs all 13 boolean render options into a `uint32_t` bitmask (`SCRIBBLY_FLAG_*`), automatically used by PHP `Markdown::render()` whenever no `mentions` map is supplied (drops Chat p99 latency to 7.4 us).
- **CSS Custom Highlight API Support (`highlight_ranges`, `scribbly_md_highlight_ranges_json`, PHP `Markdown::highlightRanges()`):** Emits exact UTF-8 byte token ranges `[start, end, kind]` for zero-DOM-bloat browser highlighting.
- **Table-Repeating & Breadcrumb-Prepended RAG Chunking (`chunk_markdown`):** Giant GFM tables split strictly on row boundaries with repeated header and delimiter rows, and `plain_text` prepends parent heading breadcrumbs (`Section > Subsection`).
- **OCR Normalizer Upgrades (`normalize_markdown`):** Expands PDF Unicode ligatures (`fi`, `fl`, `ff`, `ffi`, `ffl`), normalizes NBSP and zero-width characters, and safely rejoins OCR soft-hyphen line wraps (`docu-\nment`) outside code fences.
- **Persistent WASM Linear-Memory Buffer & SIMD128:** Updated `bindings/wasm/scribbly-md.js` to reuse its input buffer across calls (plus `renderFlags()` and `dispose()`), and documented `+simd128` builds in `INSTALL.md`.

## [0.3.1] - 2026-12-26
### Added
- **Streaming `std::io::Write` API (`render_markdown_to_writer`):** Flushes rendered HTML in bounded 32 KiB chunks directly to any writer; wired into the `scribbly-md` CLI (`BufWriter`), cutting Peak RSS by 34% on 10 MiB docs (`83.8 MB` to `55.0 MB`) and 38% on 1 MiB docs (`12.2 MB` to `7.6 MB`).

### Changed
- **Zero-`Vec` table pre-scanner:** Replaced the 3-pass `Vec<&str>` + `Vec<bool>` pre-scan in `normalize_table_code_pipes` with a single-pass SIMD `memchr` scanner that allocates nothing unless a table row contains an unescaped `|` inside backticks.
- **Zero-alloc syntax highlighter language classification & SIMD escaping:** Removed per-block `to_ascii_lowercase()` heap allocation in `highlight.rs` and switched all 28 highlight escape sites to SIMD `push_escaped_text`.
- **Heading buffer reuse:** Reused a single `plain_heading` scratch buffer across headings in `renderer.rs`.

## [0.3.0] - 2026-12-26
### Added
- **Clean Semantic HTML5 Mode (`OutputStyle::Semantic`):** Framework-free HTML5 output alongside existing `"utility"` mode (cuts HTML output size by ~4x on large documents).
- **Frontmatter Extraction (`extract_frontmatter`, C-ABI `scribbly_md_frontmatter_json`, PHP `Markdown::frontmatter()`, WASM `frontmatter()`):** Recognizes leading YAML (`---`) and TOML (`+++`) metadata blocks and omits them from HTML, plain text, and TOC output.
- **Modern Markdown Extensions:** Opt-in LaTeX math passthrough (`$...$` and `$$...$$`), definition lists (`<dl>`/`<dt>`/`<dd>`), subscript/superscript (`~sub~`, `^sup^`), wikilinks (`[[Page]]`, `[[Page|Label]]`), and safe `#anchor` same-page links.
- **Zero-Dependency CLI Binary (`scribbly-md`, ~837 KB):** `render`, `plain`, `toc`, `frontmatter`, `normalize`, and `chunks` subcommands reading from files or stdin.
- **Turnkey Web Assets:** WCAG-AA light/dark stylesheet ([`css/scribbly-hl.css`](css/scribbly-hl.css)) and zero-dep ES module WASM loader ([`bindings/wasm/scribbly-md.js`](bindings/wasm/scribbly-md.js)).
- **Head-to-Head Benchmarks:** Added reproducible ARM64 benchmarks against `comrak` 1.5, `md4c` 0.5.2, and `Parsedown` 1.7 in [`BENCHMARKS.md`](BENCHMARKS.md).

### Changed
- **SIMD Fast Paths:** Replaced the byte-by-byte inline pre-scan and HTML body escaping loops with SIMD `memchr2`/`memchr3` scanning (`src/inline.rs`, `src/escape.rs`), lifting PHP FFI throughput on 95 KB docs from 19.5 MB/s to 54.5 MB/s (2.8x faster).
- Bumped C-ABI version to `SCRIBBLY_MD_ABI_VERSION = 3` (`include/scribbly_md.h`, `bindings/php/`).

## [0.2.0] - 2026-12-26
### Changed
- Renamed project, crate, C-ABI symbols (`scribbly_md_*`), CSS syntax-highlighting tokens (`.scribbly-hl-*`), and PHP package (`gtfostudios/scribbly-md`, `Scribbly\Md\Markdown`) to `scribbly-md` for public GitHub release.
- Dual-licensed under MIT or Apache-2.0.

### Added
- Standalone PHP 8.2+ FFI package (`bindings/php/`) with Composer autoloading, clean pure-C header (`include/scribbly_md.h`), PHP-FPM `ffi.preload` example, and live smoke test (`bindings/php/tests/smoke.php`).
- Public documentation suite (`README.md`, `BENCHMARKS.md`, `INSTALL.md`, `SECURITY.md`, `TODO.md`).

## [0.1.0] - 2026-12-24
### Added
- Streaming `pulldown-cmark` 0.13 + SIMD renderer (`src/renderer.rs`, `src/inline.rs`, `src/embeds.rs`, `src/emoji.rs`, `src/escape.rs`) with full CommonMark and GFM conformance.
- Zero-regex 11-language byte syntax highlighter (`src/highlight.rs`) emitting theme-safe `.scribbly-hl-*` tokens with zero client JS.
- Document extraction and normalization helpers (`src/extract.rs`, `src/normalize.rs`): `extract_plain_text`, `extract_toc`, `normalize_markdown`, and heading-aware semantic `chunk_markdown`.
- Stable C-ABI (`include/scribbly_md.h`, ABI v2) and zero-dependency `wasm32` exports with `catch_unwind` panic safety and a 2 MiB input ceiling.
