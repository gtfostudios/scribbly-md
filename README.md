# scribbly-md

A fast, memory-safe CommonMark and GitHub Flavored Markdown engine written in Rust, built on SIMD-accelerated `pulldown-cmark` 0.13 and shipped as a Rust crate (`rlib`), a 901 to 932 KiB zero-dependency CLI (`scribbly-md`), a ~965 KiB C-ABI shared library (`libscribbly_md.so` / `.dylib` / `.dll`), WebAssembly (`wasm32-unknown-unknown`, ~504 KiB), and standalone PHP 8.2+ FFI bindings.

Named after the Australian scribbly gum (*Eucalyptus haemastoma*), whose smooth white bark is etched with natural "handwriting" trails.

**Current status:** Pre-1.0 (`v0.6.0`) | **License:** Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE)

[Install](INSTALL.md) | [Benchmarks](BENCHMARKS.md) | [Security](SECURITY.md) | [Roadmap](TODO.md) | [Changelog](CHANGELOG.md) | [crates.io](https://crates.io/crates/scribbly-md) | [Packagist](https://packagist.org/packages/gtfostudios/scribbly-md)

---

## Why We Built It

Most full-featured Markdown engines either build a full document AST in memory (burning 200 MiB on large files), pull in heavy TextMate/Oniguruma regex engines (`syntect`) just to highlight code fences, or rely on slow PHP/scripting regex loops that choke on GFM tables and adversarial inputs.

We built `scribbly-md` to give Rust, PHP, C, shell, and browser projects one tiny, fast engine:

- **Streaming O(paragraph) architecture:** Uses runtime-dispatched SIMD scanning (`AVX2`, `SSSE3`/`SSE2`, `aarch64` `NEON`, `wasm32` `simd128`, and 64-bit `SWAR`) plus `pulldown-cmark` 0.13 instead of allocating a full document AST.
- **Zero-JS, zero-regex syntax highlighting:** Built-in byte lexer for 11 language families emitting `.scribbly-hl-*` CSS spans (ships with [`css/scribbly-hl.css`](css/scribbly-hl.css) for light and dark WCAG-AA themes) with 0 KB of client JavaScript.
- **Rich modern Markdown from one small core:** Clean Semantic HTML5 or self-contained `.scribbly-*` Utility markup, YAML/TOML frontmatter extraction, LaTeX math passthrough, exact GitHub GFM alert callouts, definition lists, wikilinks, `#anchor` links, plain-text extraction, deterministic TOC outlines, noisy OCR/LLM Markdown repair, and heading-aware RAG chunking.
- **3 crate dependencies total:** `pulldown-cmark`, `serde`, and `serde_json`. Zero C regex libraries, zero `syntect`, zero `clap` bloat.

---

## Head-to-Head Numbers

Measured in one sequential session on `v0.6.0` on an idle `x86_64` AVX2 host (Intel Core i9-14900K, 32 threads, Linux 6.18.58, host load average 0.98 start to 0.98 end, PHP 8.5.4 NTS, `rustc 1.101.0`, `comrak` 1.5.0, `md4c` 0.5.2, `Parsedown` 1.8.0 safe mode).

### 10 MiB Stress Document (9.27 MiB, Native CLI: Median of 5)

| Engine | Wall Time | Throughput | Peak RSS | Binary Size |
| :--- | ---: | ---: | ---: | ---: |
| `scribbly-md` (Rust, semantic, no HL) | **68.54 ms** | **135.2 MiB/s** | **57.92 MiB** | **932 KiB** |
| `scribbly-md` (Rust, semantic + HL) | **72.18 ms** | **128.4 MiB/s** | **57.89 MiB** | **932 KiB** |
| `scribbly-md` (Rust, utility + HL) | **73.25 ms** | **126.5 MiB/s** | **57.89 MiB** | **932 KiB** |
| `comrak` 1.5.0 (Rust, `--gfm`, no HL) | 170.67 ms | 54.3 MiB/s | 202.46 MiB | 3.70 MiB |
| `comrak` 1.5.0 (Rust, `--gfm`, `syntect` CSS HL) | 809.96 ms | 11.4 MiB/s | 203.43 MiB | 3.70 MiB |
| `md4c` 0.5.2 (C, `--github`, no HL) | 44.00 ms | 210.6 MiB/s | 31.86 MiB | 226 KiB |

### 1 MiB Document With Syntax Highlighting (949 KiB, Median of 5)

| Engine | Wall Time | Throughput | Peak RSS | Result |
| :--- | ---: | ---: | ---: | :--- |
| `scribbly-md` (semantic + built-in HL) | **7.89 ms** | **117.5 MiB/s** | **8.12 MiB** | **10.1x faster, 3.2x less RAM** |
| `comrak` 1.5.0 (`--gfm --syntax-highlighting css`) | 79.91 ms | 11.6 MiB/s | 26.22 MiB | Pulls in `syntect` + `onig_sys` C regex |

### PHP 8.5 In-Process (`scribbly-md` FFI vs `Parsedown 1.8.0` Safe Mode, Median of 3)

| Corpus | `scribbly-md` (Semantic, no HL) | `scribbly-md` (Semantic + HL) | `Parsedown 1.8.0` (safe) | `p50` Ratio |
| :--- | ---: | ---: | ---: | :--- |
| Chat (128 B, 2,000 iters) | **1.75 us** (`p99` 2.47 us) | **1.75 us** (`p99` 1.92 us) | 11.30 us (`p99` 23.62 us) | **6.5x faster** |
| Medium (1,177 B, 500 iters) | **7.97 us** (`p99` 20.56 us) | **8.36 us** (`p99` 23.31 us) | 120.22 us (`p99` 191.81 us) | **14.4x to 15.1x faster** |
| Large (96,596 B, 40 iters) | **0.55 ms** (165.8 MiB/s) | **0.58 ms** (155.6 MiB/s) | 9.54 ms (9.55 MiB/s) | **16.4x to 17.5x faster** |

*(Honest trade-off: pure C `md4c` still runs roughly 1.56x faster and uses 1.8x less Peak RSS on raw unhighlighted 10 MiB HTML because it emits via raw C callbacks without Rust `String` buffering, syntax highlighting, heading slugging, or extension scanning. If you only need raw CommonMark/GFM HTML in C with zero extensions, `md4c` is hard to beat. If you want memory-safe Rust, built-in zero-JS syntax highlighting, PHP FFI/WASM, frontmatter, TOC, OCR normalization, and RAG chunking in one <1 MiB binary, `scribbly-md` beats full-AST Rust engines on both speed and RAM.)*

See [BENCHMARKS.md](BENCHMARKS.md) for full methodology, per-tier tables, `p99` tails, and reproduction steps.

---

## Quickstart

### Install via APT (Debian / Ubuntu, `arm64` & `amd64`)

```bash
curl -fsSL https://apt.gtfostudios.com/gtfo-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/gtfo-archive-keyring.gpg >/dev/null
sudo tee /etc/apt/sources.list.d/gtfo.sources >/dev/null <<'EOF'
Types: deb
URIs: https://apt.gtfostudios.com/
Suites: stable
Components: main
Signed-By: /usr/share/keyrings/gtfo-archive-keyring.gpg
EOF
sudo chmod 0644 /usr/share/keyrings/gtfo-archive-keyring.gpg /etc/apt/sources.list.d/gtfo.sources
sudo apt-get update && sudo apt-get install -y scribbly-md
```

This installs `/usr/bin/scribbly-md`, `libscribbly_md.so`, and `/usr/include/scribbly_md.h`. Prebuilt `.deb` and `.rpm` packages are also attached to [GitHub Releases](https://github.com/gtfostudios/scribbly-md/releases).

### CLI (`scribbly-md`)

```bash
cargo build --release

# Render Markdown to clean semantic HTML5 (default)
./target/release/scribbly-md render README.md > out.html

# Extract YAML/TOML frontmatter, TOC, plain text, or RAG chunks
./target/release/scribbly-md frontmatter post.md
./target/release/scribbly-md toc README.md
./target/release/scribbly-md plain article.md
./target/release/scribbly-md normalize noisy_ocr.md
./target/release/scribbly-md chunks guide.md --max-chars 1200

# Compact agent-readable inspection and extraction (--ai, --top N, 0 = all)
./target/release/scribbly-md --ai README.md
./target/release/scribbly-md inspect --ai --top 10 README.md
./target/release/scribbly-md toc --ai README.md
./target/release/scribbly-md frontmatter --ai post.md
./target/release/scribbly-md chunks --ai --top 10 guide.md
```

Default `render` output stays a raw HTML byte stream, and `toc`, `frontmatter`, and `chunks` still emit strict JSON unless `--ai` is passed explicitly. Passing `--ai` switches to a bounded `@scribbly-md` scalar summary plus schema-once `#frontmatter[shown/total]`, `#headings[shown/total]`, `#links[shown/total]`, `#chunks[shown/total]`, or `#plain[shown/total]` TSV tables, with `> omitted=N` receipts when clipped and single-line `!err scribbly-md:` errors on stderr.

### Rust (`rlib` via crates.io)

```bash
cargo add scribbly-md
```

```rust
use scribbly_md::{
    chunk_markdown, extract_frontmatter, extract_plain_text, extract_toc,
    normalize_markdown, render_markdown, OutputStyle, RenderOptions,
};

let opts = RenderOptions::default(); // Semantic HTML5, autolinks, highlighting, heading IDs, frontmatter, spoilers, emoji
let chat = RenderOptions::chat();    // Enables soft_breaks + auto_embeds for chat UIs
let gfm  = RenderOptions::strict_gfm();
let fm    = extract_frontmatter(doc);
let html  = render_markdown(doc, &opts);
let plain = extract_plain_text(doc);
let toc   = extract_toc(doc);
let clean = normalize_markdown("##NoSpace\r\n\r\n```rust\nlet x = 1;");
let rag   = chunk_markdown(doc, 1200);
```

### PHP 8.2+ FFI (`gtfostudios/scribbly-md` via Packagist)

```bash
composer require gtfostudios/scribbly-md
```

Or run the bundled smoke test directly from source:

```bash
cargo build --release
SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php
```

```php
use Scribbly\Md\Markdown;

$fm     = Markdown::frontmatter($doc);
$html   = Markdown::render($doc); // Semantic HTML5 default
$util   = Markdown::render($doc, ['output_style' => 'utility', 'allow_local_images' => true, 'local_image_prefixes' => ['/uploads/']]);
$plain  = Markdown::plainText($doc);
$toc    = Markdown::toc($doc);
$clean  = Markdown::normalize($ocrOutput);
$chunks = Markdown::chunks($doc, 1200);
```

### Browser WebAssembly (`bindings/wasm/scribbly-md.js`)

```js
import { loadScribblyMd, FLAGS } from './bindings/wasm/scribbly-md.js';

const md = await loadScribblyMd('/assets/scribbly_md.wasm');
const html = md.render('# Hello **WASM**');
const util = md.renderFlags('# Styled', FLAGS.UTILITY | FLAGS.SYNTAX_HIGHLIGHT);
const ranges = md.highlightRanges('rust', 'pub fn add() -> u32 { 42 }');
```

See [INSTALL.md](INSTALL.md) for PHP-FPM `ffi.preload` setup, C-ABI integration, CSS theme usage, and WebAssembly builds.

---

## Core Features

- **CommonMark + GFM:** Tables (with or without outer pipes, escaped pipes, inline code with pipes), task lists, strikethrough, footnotes, nested lists, nested blockquotes, `#anchor` links, angle-bracket `mailto:` email autolinks, and backslash escapes.
- **Two Output Styles, Presets & Custom Class Overrides:** Defaults to clean framework-free `"semantic"` HTML5 (`RenderOptions::default()`), with opt-in self-contained `.scribbly-*` `"utility"` markup (styled with [`css/scribbly-prose.css`](css/scribbly-prose.css) via `--scribbly-*` custom properties), `RenderOptions::chat()` and `RenderOptions::strict_gfm()` presets, plus optional per-slot `class_overrides` (`HashMap<String, String>`, HTML-attribute-escaped) for custom design systems.
- **Frontmatter (`YAML` & `TOML`):** Recognizes leading `---` and `+++` blocks, omits them from rendered HTML/plain text/TOC, and exposes them via `extract_frontmatter()`.
- **Optional Modern Extensions:** LaTeX math passthrough (`$...$` and `$$...$$`), definition lists (`<dl>`/`<dt>`/`<dd>`), subscript/superscript (`~sub~`, `^sup^`), wikilinks (`[[Page]]`, `[[Page|Label]]`), GFM alert callouts (`> [!NOTE|TIP|IMPORTANT|WARNING|CAUTION]`, emitting exact GitHub `.markdown-alert-{note,tip,important,warning,caution}` in Semantic mode or `.scribbly-callout-*` in Utility mode), toggleable cross-event spoilers (`||**bold** secret||`, `.scribbly-spoiler` in Semantic mode or `.scribbly-spoiler-btn` button in Utility mode), toggleable emoji shortcodes, bare-URL autolinking, pre-resolved `@mentions` (`.scribbly-mention`), standalone YouTube/X auto-embeds (`.scribbly-embed-*`), preserved `<img title="...">` attributes, and Mermaid `<pre class="mermaid">` passthrough.
- **Zero-JS Syntax Highlighting & CSS Custom Highlight API:** Byte-level lexer for 11 language families (`php`, `rust`, `js`/`ts`, `json`, `sql`, `bash`, `python`, `c`/`c++`/`c#`/`go`/`java`/`kotlin`, `html`/`xml`, `css`, `yaml`/`toml`) built around a direct `HighlightSink` with a 64 KiB cap per block, a reference light/dark stylesheet at [`css/scribbly-hl.css`](css/scribbly-hl.css), and `highlight_ranges()` (Rust, C-ABI, PHP FFI, and WASM `highlightRanges()`) with zero intermediate HTML allocation.
- **Document, OCR & RAG Utilities:** `extract_plain_text`, `extract_toc`, `extract_frontmatter`, `normalize_markdown` (repairs BOMs, CRLF, PDF ligatures `fi`/`fl`/`ff`/`ffi`/`ffl`, NBSP/zero-width chars, Unicode Tag/Bidi smuggling, OCR soft-hyphen line wraps, ragged tables, missing heading spaces, and unclosed fences), and `chunk_markdown` (heading-aware RAG chunker with breadcrumb prepending, table-header-repeating row splits, deterministic `content_hash`, and accurate UTF-8 `start_byte`/`end_byte` spans per sub-split chunk and split table body rows).
- **Hardened C-ABI & WASM:** 10-symbol C ABI (`include/scribbly_md.h`, ABI v5) with a zero-JSON `scribbly_md_render_flags` bitmask fast path (16 flags including `SCRIBBLY_FLAG_UTILITY`, `ALLOW_LOCAL_IMAGES`, `SPOILERS`, `EMOJI_SHORTCODES`), `std::panic::catch_unwind` on every boundary, strict O(n) DoS immunity, a 2 MiB input limit, CommonMark / RFC 3986 URL percent-encoding across links, autolinks, wikilinks, and mentions, prefix-restricted `allow_local_images` (`local_image_prefixes`), optional `image_host_allowlist` zero-click exfiltration defense, and mandatory raw-HTML escaping.

---

## Testing & Verification

| Suite | Command | Coverage |
| :--- | :--- | :--- |
| Rust unit + spec + C-ABI + CLI tests | `cargo test` | 53 passed, 0 failed, 1 ignored (32 lib tests + 8 CLI `--ai` unit tests + 10 clean-room `spec_conformance` tests + 3 `cli_ai` integration tests + 1 `#[ignore]` official `spec.txt`/`extensions.txt` audit) |
| Strict Clippy & format | `cargo fmt --check && cargo clippy --all-targets -- -D warnings` | Zero compiler or lint warnings |
| PHP FFI smoke test | `SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php` | 15 live assertions across all PHP FFI methods (ABI v5) |
| GitHub Actions CI | [`.github/workflows/ci.yml`](.github/workflows/ci.yml) | Runs `fmt`, `clippy`, `test`, `build --release`, `wasm32-unknown-unknown` check, and PHP 8.3/8.4 FFI smoke test |

### Official CommonMark 0.31.2 + GFM 0.29 Spec Audit (`#[ignore]`)

Because the upstream `cmark-gfm` spec fixtures are CC-BY-SA and this repository is dual MIT/Apache-2.0, the fixtures are not committed. Running `official_spec_txt_audit` locally with `RenderOptions::strict_gfm()` plus `allow_external_images: true` reports zero genuine discrepancies and zero omitted `<img>` `title` attributes:

- **`spec.txt` (672 examples):** 360 exact matches, 72 raw HTML escaped (including GFM `tagfilter`), 71 trailing newline stripped in `<pre><code>`, 37 inter-tag whitespace differences, 32 HTML5 void/checkbox differences, 30 URL scheme/empty/relative paths blocked, 25 safe link/lazy image/title/task-list attributes (`delta_img_title_omitted=0`, down from 9 in `v0.4.2`), 21 quote entity style differences, 11 GFM autolinks disabled, 9 nested `<strong>` differences (`pulldown-cmark` CommonMark vs `cmark-gfm` Rule 13), 3 code-fence language strings sanitized, 1 empty `alt="Image"` fallback, and **0 discrepancies**.
- **`extensions.txt` (30 examples):** 4 exact matches, 16 inter-tag whitespace differences, 3 footnote markup style differences, 2 raw HTML escaped, 2 URL/autolink blocked inside `<del>`/`<table>`, 1 GFM autolink disabled, 1 safe link/lazy image attribute, 1 `cmark-ignore` marker, and **0 discrepancies**.

```bash
SCRIBBLY_SPEC_TXT=/path/to/cmark-gfm/test/spec.txt \
SCRIBBLY_GFM_EXT_TXT=/path/to/cmark-gfm/test/extensions.txt \
cargo test --test spec_conformance official_spec_txt_audit -- --ignored --nocapture
```

---

## Help Us Test & License

`scribbly-md` is pre-1.0 (`v0.6.0`). If you hit a CommonMark edge case, a syntax-highlighting quirk, or an FFI issue on your platform, please open an issue with the minimal Markdown input and your OS/PHP/Rust versions.

For security reports, see [SECURITY.md](SECURITY.md). Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
