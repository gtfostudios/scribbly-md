# Security Policy

## Reporting a Vulnerability

Please report security issues privately through GitHub Security Advisories on this repository. Include a minimal Markdown input that reproduces the issue and the output you observed.

## Threat Model & Defenses

`scribbly-md` is designed to render untrusted user-submitted Markdown (chat messages, forum posts, OCR dumps, and LLM responses) inside multi-tenant web applications.

- **Raw HTML is always escaped:** Inline and block raw HTML events from `pulldown-cmark` are HTML-escaped rather than passed through to the DOM. In the official `cmark-gfm` audit run against `v0.5.0`, all 74 raw-HTML examples (72 in `spec.txt` including GFM `tagfilter`, plus 2 in `extensions.txt`) were escaped.
- **Strict URL allowlisting, local image prefixes & zero-click exfiltration defense:** Links, bare URL autolinks, wikilinks, mentions, `mailto:` email autolinks, and images reject `javascript:`, `data:`, `vbscript:`, and userinfo-spoofed URLs, and percent-encode unsafe `href`/`src` bytes per CommonMark / RFC 3986 (`push_escaped_href()`). Local images are disabled by default (`allow_local_images: false`); when enabled, `is_safe_local_image_url()` accepts only root-relative `/...` paths without `//`, `..` segments, backslashes, or ASCII controls, and enforces `local_image_prefixes` when non-empty. External images are also disabled by default (`allow_external_images: false`), with an optional `image_host_allowlist` for trusted CDNs. Image `title` attributes and `class_overrides` values are HTML-attribute-escaped via `push_escaped()`. In the `v0.6.0` spec audit, all 32 disallowed, empty, relative-without-leading-`/`, or disabled-autolink URL examples (30 in `spec.txt`, 2 in `extensions.txt`) were handled as designed, with `delta_img_title_omitted=0` and `discrepancy=0`.
- **Invisible Unicode smuggling defense:** Strips Unicode Tag block (`U+E0000..=U+E007F`) and Bidi override/isolate characters (`U+202A..=U+202E`, `U+2066..=U+2069`) during rendering and normalization with a zero-allocation ASCII fast path.
- **Hard 2 MiB input ceiling:** C-ABI and WASM entrypoints reject inputs larger than `MAX_INPUT_BYTES` (2 MiB) with error code `3`, protecting worker processes from paste bombs.
- **Zero regex backtracking & strict O(n) inline bounds:** Parsing, syntax highlighting (64 KiB per-block cap, direct `HighlightSink` without intermediate HTML re-parsing), and inline extension scanning (single reverse-pass spoiler lookup, `push_escaped_text()` on spoiler plain segments, and toggleable/short-circuited wikilink, spoiler, and emoji delimiters) run in linear time, verified by a CPU-time adversarial DoS regression test in `cargo test`.
- **Panic isolation across FFI:** Every `extern "C"` entrypoint wraps execution in `std::panic::catch_unwind` and returns error code `2` instead of unwinding across the C ABI.
- **Hardened PHP-FPM deployment:** Designed to run under `ffi.enable = preload` (`FFI::scope('scribbly_md')`, ABI v5) so web workers never need general runtime `FFI::cdef()` privileges.
- **Continuous verification:** GitHub Actions (`.github/workflows/ci.yml`) runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `wasm32-unknown-unknown` checks, and PHP 8.3/8.4 FFI smoke tests on every push and pull request.

## Unsafe Code Scope

All parsing, rendering, normalization, extraction, escaping, inline scanning, emoji lookup, embed parsing, and syntax highlighting modules enforce `#[forbid(unsafe_code)]`. `unsafe` is strictly quarantined to:

- `src/simd.rs`: runtime-dispatched CPU SIMD byte scanning and UTF-8 counting leaf kernels (`AVX2`, `SSSE3`/`SSE2`, `aarch64` `NEON`, `wasm32` `simd128`) with explicit `// SAFETY:` invariants and zero-unsafe 64-bit `SWAR` parity tests.
- `src/lib.rs`: the thin C-ABI and `wasm32` pointer-boundary shims that accept raw byte slices from callers and free returned buffers via `scribbly_md_free`.
