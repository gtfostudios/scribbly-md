# Security Policy

## Reporting a Vulnerability

Please report security issues privately through GitHub Security Advisories on this repository. Include a minimal Markdown input that reproduces the issue and the output you observed.

## Threat Model & Defenses

`scribbly-md` is designed to render untrusted user-submitted Markdown (chat messages, forum posts, OCR dumps, and LLM responses) inside multi-tenant web applications.

- **Raw HTML is always escaped:** Inline and block raw HTML events from `pulldown-cmark` are HTML-escaped rather than passed through to the DOM.
- **Strict URL allowlisting:** Links and images reject `javascript:`, `data:`, `vbscript:`, and other non-allowlisted schemes. External images are disabled by default (`allow_external_images: false`).
- **Hard 2 MiB input ceiling:** C-ABI and WASM entrypoints reject inputs larger than `MAX_INPUT_BYTES` (2 MiB) with error code `3`, protecting worker processes from paste bombs.
- **Zero regex backtracking:** Parsing and syntax highlighting run in linear time (`pulldown-cmark` + byte-level lexer with a 64 KiB per-block highlight cap), preventing ReDoS stalls.
- **Panic isolation across FFI:** Every `extern "C"` entrypoint wraps execution in `std::panic::catch_unwind` and returns error code `2` instead of unwinding across the C ABI.
- **Hardened PHP-FPM deployment:** Designed to run under `ffi.enable = preload` (`FFI::scope('scribbly_md')`) so web workers never need general runtime `FFI::cdef()` privileges.

## Unsafe Code Scope

All parsing, rendering, normalization, extraction, and syntax highlighting code is safe Rust. `unsafe` is strictly isolated to the thin C-ABI (`src/lib.rs`) and `wasm32` pointer-boundary shims that accept raw byte slices from callers and free returned buffers via `scribbly_md_free`.
