# scribbly-md

A fast, memory-safe CommonMark and GitHub Flavored Markdown engine written in Rust, built on SIMD-accelerated `pulldown-cmark` 0.13 and shipped as a Rust crate (`rlib`), an 837 KB zero-dependency CLI (`scribbly-md`), a 901 KB C-ABI shared library (`libscribbly_md.so` / `.dylib` / `.dll`), WebAssembly (`wasm32-unknown-unknown`), and standalone PHP 8.2+ FFI bindings.

Named after the Australian scribbly gum (*Eucalyptus haemastoma*), whose smooth white bark is etched with natural "handwriting" trails.

**Current status:** Pre-1.0 (`v0.4.1`) | **License:** Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE)

[Install](INSTALL.md) | [Benchmarks](BENCHMARKS.md) | [Security](SECURITY.md) | [Roadmap](TODO.md) | [Changelog](CHANGELOG.md)

---

## Why We Built It

Most full-featured Markdown engines either build a full document AST in memory (burning 200+ MB on large files), pull in heavy TextMate/Oniguruma regex engines (`syntect`) just to highlight code fences, or rely on slow PHP/scripting regex loops that choke on GFM tables and adversarial inputs.

We built `scribbly-md` to give Rust, PHP, C, shell, and browser projects one tiny, fast engine:

- **Streaming O(paragraph) architecture:** Uses SIMD `memchr` inline fast paths and `pulldown-cmark` 0.13 NEON/AVX2 scanning instead of allocating a full document AST.
- **Zero-JS, zero-regex syntax highlighting:** Built-in byte lexer for 11 language families emitting `.scribbly-hl-*` CSS spans (ships with [`css/scribbly-hl.css`](css/scribbly-hl.css) for light and dark WCAG-AA themes) with 0 KB of client JavaScript.
- **Rich modern Markdown out of one small core:** Supports clean Semantic HTML5 or Utility-class output, YAML/TOML frontmatter extraction, LaTeX math passthrough, GFM alert callouts, definition lists, wikilinks, `#anchor` links, plain-text extraction, deterministic TOC outlines, noisy OCR/LLM Markdown repair, and heading-aware RAG chunking.
- **4 crate dependencies total:** `pulldown-cmark`, `memchr`, `serde`, and `serde_json`. Zero C regex libraries, zero `syntect`, zero `clap` bloat.

---

## Head-to-Head Numbers

Measured on a Raspberry Pi 5 (ARM Cortex-A76 `aarch64`, 4 cores, Ubuntu Linux, PHP 8.5.4 NTS). All competitors compiled from source with release optimizations (`comrak` 1.5.0, `md4c` 0.5.2 `gcc -O3`, `Parsedown` 1.7 safe mode).

### 10 MiB Stress Document (Native CLI: Speed & Peak RAM)

| Engine | Wall Time | Throughput | CPU (user + sys) | Peak RSS | Binary Size |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `scribbly-md` (Rust, semantic, no HL) | **0.19 s** | **50.0 MB/s** | 0.19 s | **55.3 MB** | **837 KB** |
| `scribbly-md` (Rust, semantic + HL) | **0.21 s** | **45.2 MB/s** | 0.20 s | **55.0 MB** | **837 KB** |
| `comrak` 1.5 (Rust, `--gfm`, no HL) | 0.57 s | 16.7 MB/s | 0.56 s | 201.3 MB | 4.2 MB |
| `md4c` 0.5.2 (C, `--github`, no HL) | 0.12 s | 79.0 MB/s | 0.11 s | 33.1 MB | 268 KB |

### 1 MiB Document With Syntax Highlighting (`scribbly-md` vs `comrak` + `syntect`)

| Engine | Wall Time | CPU (user + sys) | Peak RSS | Result |
| :--- | ---: | ---: | ---: | :--- |
| `scribbly-md` (semantic + built-in HL) | **0.02 s** | **0.01 s** | **7.6 MB** | **30x faster wall, 60x less CPU, 3.7x less RAM** |
| `comrak` 1.5 (`--gfm --syntax-highlighting css`) | 0.61 s | 0.60 s | 28.5 MB | Pulls in `syntect` + `onig_sys` C regex |

### PHP 8.5 In-Process (`scribbly-md` FFI vs `Parsedown 1.7`)

| Corpus | `scribbly-md` FFI (Semantic) | `scribbly-md` FFI (+ HL) | `Parsedown 1.7` (safe) | Speedup |
| :--- | ---: | ---: | ---: | :--- |
| Chat (132 B, 2,000 iters) | **6.8 us** (18.0 MB/s) | **6.8 us** (18.1 MB/s) | 39.0 us (3.2 MB/s) | **5.7x faster** |
| Medium (1.3 KB, 500 iters) | **27.4 us** (44.5 MB/s) | **31.1 us** (38.5 MB/s) | 372.3 us (3.3 MB/s) | **13.6x faster** |
| Large (95 KB, 40 iters) | **1.69 ms** (54.5 MB/s) | **1.98 ms** (45.9 MB/s) | 33.90 ms (2.7 MB/s) | **20.1x faster** |

*(Honest trade-off: pure C `md4c` is still ~1.6x faster and uses half the RSS on raw unhighlighted HTML because it writes via raw C callbacks without Rust `String` buffering, syntax highlighting, heading slugging, or extension scanning. If you only need raw CommonMark/GFM HTML in C with zero extensions, `md4c` is tough to beat. If you want memory-safe Rust, built-in zero-JS syntax highlighting, PHP FFI/WASM, frontmatter, TOC, OCR normalization, and RAG chunking in one 837 KB package, `scribbly-md` beats full-AST Rust engines by 3x to 30x.)*

See [BENCHMARKS.md](BENCHMARKS.md) for full methodology, per-tier tables, and reproduction steps.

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
```

### Rust (`rlib`)

```rust
use scribbly_md::{
    chunk_markdown, extract_frontmatter, extract_plain_text, extract_toc,
    normalize_markdown, render_markdown, OutputStyle, RenderOptions,
};

let opts = RenderOptions {
    output_style: OutputStyle::Semantic,
    soft_breaks: false,
    math: true,
    wikilinks: true,
    ..Default::default()
};
let fm    = extract_frontmatter(doc);
let html  = render_markdown(doc, &opts);
let plain = extract_plain_text(doc);
let toc   = extract_toc(doc);
let clean = normalize_markdown("##NoSpace\r\n\r\n```rust\nlet x = 1;");
let rag   = chunk_markdown(doc, 1200);
```

### PHP 8.2+ FFI (`bindings/php/`)

```bash
cargo build --release
SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php
```

```php
use Scribbly\Md\Markdown;

$fm     = Markdown::frontmatter($doc);
$html   = Markdown::render($doc, ['output_style' => 'semantic', 'math' => true, 'soft_breaks' => false]);
$plain  = Markdown::plainText($doc);
$toc    = Markdown::toc($doc);
$clean  = Markdown::normalize($ocrOutput);
$chunks = Markdown::chunks($doc, 1200);
```

### Browser WebAssembly (`bindings/wasm/scribbly-md.js`)

```js
import { loadScribblyMd } from './bindings/wasm/scribbly-md.js';

const md = await loadScribblyMd('/assets/scribbly_md.wasm');
const html = md.render('# Hello **WASM**', { output_style: 'semantic' });
```

See [INSTALL.md](INSTALL.md) for PHP-FPM `ffi.preload` setup, C-ABI integration, CSS theme usage, and WebAssembly builds.

---

## Core Features

- **CommonMark + GFM:** Tables (with or without outer pipes, escaped pipes, inline code with pipes), task lists, strikethrough, footnotes, nested lists, nested blockquotes, `#anchor` links, and backslash escapes.
- **Two Output Styles:** `"semantic"` (clean, framework-free HTML5) and `"utility"` (styled utility-class markup with copyable code-block headers).
- **Frontmatter (`YAML` & `TOML`):** Recognizes leading `---` and `+++` blocks, omits them from rendered HTML/plain text/TOC, and exposes them via `extract_frontmatter()`.
- **Optional Modern Extensions:** LaTeX math passthrough (`$...$` and `$$...$$`), definition lists (`<dl>`/`<dt>`/`<dd>`), subscript/superscript (`~sub~`, `^sup^`), wikilinks (`[[Page]]`, `[[Page|Label]]`), GFM alert callouts (`> [!NOTE|TIP|IMPORTANT|WARNING|CAUTION]`), cross-event spoilers (`||**bold** secret||`), bare-URL autolinking, emoji shortcodes, pre-resolved `@mentions`, standalone YouTube/X auto-embeds, and Mermaid `<pre class="mermaid">` passthrough.
- **Zero-JS Syntax Highlighting & CSS Custom Highlight API:** Byte-level lexer for 11 language families (`php`, `rust`, `js`/`ts`, `json`, `sql`, `bash`, `python`, `c`/`c++`/`c#`/`go`/`java`/`kotlin`, `html`/`xml`, `css`, `yaml`/`toml`) with a 64 KiB cap per block, a reference light/dark stylesheet at [`css/scribbly-hl.css`](css/scribbly-hl.css), and `highlight_ranges()` for zero-DOM-bloat browser `CSS.highlights`.
- **Document, OCR & RAG Utilities:** `extract_plain_text`, `extract_toc`, `extract_frontmatter`, `normalize_markdown` (repairs BOMs, CRLF, PDF ligatures `fi`/`fl`/`ff`/`ffi`/`ffl`, NBSP/zero-width chars, Unicode Tag/Bidi smuggling, OCR soft-hyphen line wraps, ragged tables, missing heading spaces, and unclosed fences), and `chunk_markdown` (heading-aware RAG chunker with breadcrumb prepending, table-header-repeating row splits, deterministic `content_hash`, and `start_byte`/`end_byte` spans).
- **Hardened C-ABI & WASM:** 10-symbol C ABI (`include/scribbly_md.h`, ABI v4) with a zero-JSON `scribbly_md_render_flags` bitmask fast path, `std::panic::catch_unwind` on every boundary, strict O(n) DoS immunity, a 2 MiB input limit, CommonMark `HREF_SAFE` percent-encoding, optional `image_host_allowlist` zero-click exfiltration defense, and mandatory raw-HTML escaping.

---

## Testing & Verification

| Suite | Command | Coverage |
| :--- | :--- | :--- |
| Rust unit + spec + C-ABI tests | `cargo test` | 26 tests covering CommonMark 0.31.2, GFM 0.29, callouts, semantic mode, frontmatter, math, wikilinks, spoilers, syntax highlighting + ranges, TOC, OCR normalizer, table-repeating + hashed RAG chunker, Unicode smuggling, image host allowlist, adversarial O(n) DoS, C-ABI bounds |
| Strict Clippy & format | `cargo fmt --check && cargo clippy --all-targets -- -D warnings` | Zero compiler or lint warnings on ARM64 and x86_64 |
| PHP FFI smoke test | `SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php` | 10 live assertions across all 7 PHP FFI methods (ABI v4) |

---

## Help Us Test & License

`scribbly-md` is pre-1.0 (`v0.4.1`). If you hit a CommonMark edge case, a syntax-highlighting quirk, or an FFI issue on your platform, please open an issue with the minimal Markdown input and your OS/PHP/Rust versions.

For security reports, see [SECURITY.md](SECURITY.md). Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
