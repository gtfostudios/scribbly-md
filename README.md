# scribbly-md

A fast, memory-safe CommonMark and GitHub Flavored Markdown engine written in Rust, built on SIMD-accelerated `pulldown-cmark` 0.13 and shipped as a Rust crate (`rlib`), a compact C-ABI shared library (`libscribbly_md.so` / `.dylib` / `.dll`), WebAssembly (`wasm32-unknown-unknown`), and standalone PHP 8.2+ FFI bindings.

Named after the Australian scribbly gum (*Eucalyptus haemastoma*), whose smooth white bark is etched with natural "handwriting" trails.

**Current status:** Pre-1.0 (`v0.2.0`) | **License:** Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE)

[Install](INSTALL.md) | [Benchmarks](BENCHMARKS.md) | [Security](SECURITY.md) | [Roadmap](TODO.md) | [Changelog](CHANGELOG.md)

---

## Why We Built It

Regex-based Markdown parsers in PHP and scripting languages struggle once you feed them real-world GFM tables, nested lists, OCR dumps, or adversarial inputs. We also got tired of maintaining separate server-side and client-side renderers that disagreed on edge cases, plus shipping heavy JavaScript syntax highlighters just to colorize a code fence.

We built `scribbly-md` around four practical goals:

- **One spec-compliant engine everywhere:** Use the same Rust core in Rust services, PHP-FPM via `ffi.preload`, C/C++ callers, and browser WASM.
- **Zero-JS syntax highlighting:** Highlight 11 language families on the server with a byte-level lexer that emits `.scribbly-hl-*` CSS spans and adds 0 KB of client JavaScript.
- **Built-in document utilities:** Include plain-text extraction (for TTS and full-text search), deterministic heading TOC outlines, noisy OCR/LLM Markdown repair, and heading-aware RAG chunking in the same library.
- **Predictable memory and latency:** Enforce a hard 2 MiB input cap, linear-time parsing with zero regex backtracking, and Copy-on-Write `.so` page sharing across PHP-FPM workers (~4 KB private RAM per worker).

---

## Head-to-Head Numbers

Measured on a Raspberry Pi 5 (ARM Cortex-A76 `aarch64`, 4 cores, PHP 8.5.4 NTS + OPcache JIT + APCu 32 MB) across a 6-tier corpus (chat messages, forum posts, 80-row GFM tables, 23 KB OCR docs, 50-message chat loops, and adversarial ReDoS/XSS payloads).

| Metric | Pure PHP Regex Parser | `scribbly-md` Cold FFI | `scribbly-md` + APCu Warm | Result |
| :--- | ---: | ---: | ---: | :--- |
| Total wall time (6-tier suite) | 2,056.7 ms | **220.5 ms** | **17.3 ms** | 9.3x faster (cold), 118.9x (warm) |
| Total CPU time (`getrusage`) | 2,054.8 ms | **217.2 ms** | **17.3 ms** | 89.4% less CPU (cold), 99.2% (warm) |
| GFM table stress p50 (7.8 KB) | 4,209.6 us | **284.4 us** | **10.9 us** | 14.8x faster (cold) |
| Adversarial ReDoS/XSS p99 | 3,010.9 us | **325.0 us** | **15.4 us** | 9.3x lower tail latency |
| PHP peak heap | 1.364 MB | **1.004 MB** | **1.004 MB** | 26.4% less PHP heap |
| Conformance suite | 10 / 24 (41.7%) | **28 / 28 (100%)** | **28 / 28 (100%)** | Full CommonMark + GFM parity |

Cold `scribbly-md` timings above include server-side syntax highlighting, GFM alert callouts, bare-URL autolinking, and spoiler parsing, which the pure-PHP baseline did not perform.

*(One honest trade-off: HTML output currently uses opinionated utility-class markup for tables, callouts, spoilers, and code blocks rather than a pluggable template engine. If you need custom HTML class names without post-processing, you will want to fork or wait for configurable class-name hooks on the roadmap.)*

See [BENCHMARKS.md](BENCHMARKS.md) for full per-tier numbers, multi-core scaling, and reproduction steps.

---

## Quickstart

### Rust (`rlib`)

```rust
use scribbly_md::{chunk_markdown, extract_plain_text, extract_toc, normalize_markdown, render_markdown, RenderOptions};

let opts = RenderOptions {
    soft_breaks: false,
    ..Default::default()
};
let html  = render_markdown("# Hello **World**\n\n> [!TIP]\n> Fast Rust Markdown.", &opts);
let plain = extract_plain_text("# Hello **World**");
let toc   = extract_toc("# Overview\n\n## Setup");
let clean = normalize_markdown("##NoSpace\r\n\r\n```rust\nlet x = 1;");
let rag   = chunk_markdown("# Guide\n\nIntro.\n\n## Install\n\nRun build.", 1200);
```

### PHP 8.2+ FFI (`bindings/php/`)

Build the shared library and run the included smoke test:

```bash
cargo build --release
SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php
```

```php
use Scribbly\Md\Markdown;

$html   = Markdown::render("# Hello **World**\n\n> [!TIP]\n> Preload via ffi.preload in PHP-FPM.");
$plain  = Markdown::plainText($md);
$toc    = Markdown::toc($md);
$clean  = Markdown::normalize($ocrOutput);
$chunks = Markdown::chunks($md, 1200);
```

See [INSTALL.md](INSTALL.md) for PHP-FPM `ffi.preload` setup, C-ABI integration, and WebAssembly builds.

---

## Core Features

- **CommonMark + GFM:** Tables (with or without outer pipes, escaped pipes, inline code with pipes), task lists, strikethrough, footnotes, nested lists, nested blockquotes, and backslash escapes.
- **GFM Alert Callouts:** `> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`, `> [!WARNING]`, and `> [!CAUTION]` rendered as `<aside class="ui-prose-callout ...">` blocks.
- **Zero-JS Syntax Highlighting:** Byte-level lexer covering 11 language families (`php`, `rust`, `js`/`ts`, `json`, `sql`, `bash`, `python`, `c`/`c++`/`c#`/`go`/`java`/`kotlin`, `html`/`xml`, `css`, `yaml`/`toml`), emitting `.scribbly-hl-*` spans with a 64 KiB cap per block.
- **Rich Prose Extensions:** Cross-event spoilers (`||**bold** spoiler||`), bare-URL autolinking with smart trailing punctuation trimming, emoji shortcodes, pre-resolved `@mentions` (zero FFI callbacks), standalone YouTube/X auto-embeds, and Mermaid `<pre class="mermaid">` passthrough.
- **Document & AI Pipeline Utilities:** `extract_plain_text`, `extract_toc` (matching rendered heading `id="..."` anchors with deduplication), `normalize_markdown` (repairs BOMs, CRLF, ragged OCR tables, missing heading spaces, and unclosed fences), and `chunk_markdown` (heading-aware RAG chunker).
- **Hardened C-ABI & WASM:** 7-symbol C ABI (`include/scribbly_md.h`, ABI v2) with `std::panic::catch_unwind` on every boundary, a 2 MiB input limit, strict URL allowlisting, and mandatory raw-HTML escaping.

---

## Testing & Verification

| Suite | Command | Coverage |
| :--- | :--- | :--- |
| Rust unit + C-ABI tests | `cargo test` | GFM tables, callouts, spoilers, syntax highlighting, TOC, normalizer, RAG chunker, XSS, C-ABI bounds |
| Strict Clippy & format | `cargo fmt --check && cargo clippy --all-targets -- -D warnings` | Zero compiler or lint warnings |
| PHP FFI smoke test | `SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php` | Live `FFI::cdef()` round-trip across all 5 PHP methods |

---

## Help Us Test & License

`scribbly-md` is pre-1.0 (`v0.2.0`). If you hit a CommonMark edge case, a syntax-highlighting quirk, or an FFI issue on your platform, please open an issue with the minimal Markdown input and your OS/PHP/Rust versions.

For security reports, see [SECURITY.md](SECURITY.md). Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
