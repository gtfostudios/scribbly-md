# Roadmap & TODO

## Planned

- Rerun `BENCHMARKS.md` on an idle 4-core host to publish uncontended `v0.6.0` wall-clock throughput and PHP `p99` latency (the `v0.4.2` baseline run ran under host load average 39.06 to 30.05).
- Publish crate to crates.io and PHP bindings to Packagist (metadata is ready in `Cargo.toml` and `bindings/php/composer.json`).
- Optional per-tag custom CSS class map overrides inside `RenderOptions` for custom design systems.
- Prebuilt GitHub Release binaries for `macos-arm64` and `wasm32` (Linux `arm64`/`amd64` `.deb`/`.rpm` and APT packages are already available).

## Completed in v0.6.0

- Replaced all framework utility classes and `.ui-*` / `--color-*` tokens with standalone `.scribbly-*` classes, `--scribbly-*` CSS custom properties (`css/scribbly-prose.css`), and `data-scribbly-*` hooks.
- Aligned Semantic GFM alerts to exact GitHub `.markdown-alert-{note,tip,important,warning,caution}` classes and made Semantic embeds framework-free.
- Added quarantined runtime-dispatched SIMD leaf module (`src/simd.rs`: AVX2, SSSE3/SSE2, aarch64 NEON, wasm32 simd128, 64-bit SWAR) with `#[forbid(unsafe_code)]` on all 8 upper modules and dropped the direct `memchr` dependency.

## Completed in v0.5.0

- C-ABI v5 with clean Practical GFM + Docs defaults (`Semantic` default, `SCRIBBLY_FLAG_UTILITY` on bit 0), `RenderOptions::chat()`, and `RenderOptions::strict_gfm()`.
- Removed all app-specific residue and replaced with generic `allow_local_images`, `local_image_prefixes`, `spoilers`, and `emoji_shortcodes` toggles.
- Preserved escaped `<img title="...">` attributes (`spec.txt` `delta_img_title_omitted` dropped from `9` to `0`, `discrepancy=0`).
- Added standalone WCAG-AA `css/scribbly-prose.css`, crates.io/Packagist metadata, expanded PHP smoke tests (14 assertions), and CPU-time DoS test measurement via `/proc/self/stat`.

## Completed in v0.4.2

- Clean-room CommonMark 0.31.2 + GFM 0.29 conformance suite (`tests/spec_conformance.rs`) and `#[ignore]` official `spec.txt`/`extensions.txt` audit runner (no CC-BY-SA fixtures committed), wired into `.github/workflows/ci.yml`.
- Zero-intermediate-HTML `HighlightSink` refactor and WASM `highlightRanges(lang, code)` export.
- Accurate UTF-8 `start_byte`/`end_byte` chunk offsets for sub-split chunks and split GFM table body rows.
- `LinkType::Email` `mailto:` autolink fix (`spec.txt` `#612` and `#613`).

## Intentionally Out of Scope

- Passing through raw untrusted `<script>` or arbitrary HTML tags (security by construction comes first).
- Pull-in of heavy runtime syntax-highlighting grammars like Tree-sitter or TextMate/Oniguruma regexes (keeps the CLI and `.so` under 1 MiB and highlighting sub-millisecond).
- Built-in caching layer inside Rust (callers should layer APCu, Redis, or in-memory caches at the application boundary).
