# Changelog

All notable changes to `scribbly-md` are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
