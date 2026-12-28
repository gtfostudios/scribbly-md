# Roadmap & TODO

## Planned

- Rerun `BENCHMARKS.md` on an idle 4-core host to publish uncontended wall-clock throughput and PHP `p99` latency (the v0.4.2 single-session run ran under host load average 39.06 to 30.05).
- Emit optional `title` attributes on `<img>` elements in `emit_image()` (9 examples in `spec.txt` currently omit `title`).
- Publish crate to crates.io and PHP bindings to Packagist once `RenderOptions` stabilizes for `1.0`.
- Optional per-tag custom CSS class map overrides inside `RenderOptions` for custom design systems.
- Prebuilt GitHub Release binaries for `macos-arm64` and `wasm32` (Linux `arm64`/`amd64` `.deb`/`.rpm` and APT packages are already available).

## Completed in v0.4.2

- Clean-room CommonMark 0.31.2 + GFM 0.29 conformance suite (`tests/spec_conformance.rs`) and `#[ignore]` official `spec.txt`/`extensions.txt` audit runner (no CC-BY-SA fixtures committed), wired into `.github/workflows/ci.yml`.
- Zero-intermediate-HTML `HighlightSink` refactor and WASM `highlightRanges(lang, code)` export.
- Accurate UTF-8 `start_byte`/`end_byte` chunk offsets for sub-split chunks and split GFM table body rows.
- `LinkType::Email` `mailto:` autolink fix (`spec.txt` `#612` and `#613`).

## Intentionally Out of Scope

- Passing through raw untrusted `<script>` or arbitrary HTML tags (security by construction comes first).
- Pull-in of heavy runtime syntax-highlighting grammars like Tree-sitter or TextMate/Oniguruma regexes (keeps the CLI and `.so` under 1 MiB and highlighting sub-millisecond).
- Built-in caching layer inside Rust (callers should layer APCu, Redis, or in-memory caches at the application boundary).
