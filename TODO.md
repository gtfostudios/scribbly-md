# Roadmap & TODO

## Planned

- Prebuilt GitHub Release binaries for `macos-arm64` (Linux `arm64`/`amd64` `.deb`/`.rpm`, APT packages, `wasm32` baseline + `simd128` bundles, crates.io, and Packagist are live).

## Completed in v0.6.0

- Published `scribbly-md` `0.6.0` to [crates.io](https://crates.io/crates/scribbly-md) and `gtfostudios/scribbly-md` `v0.6.0` to [Packagist](https://packagist.org/packages/gtfostudios/scribbly-md), alongside automated Linux `amd64`/`arm64` `.deb`/`.rpm` + `wasm32` bundles in `.github/workflows/release.yml` and signed APT packages at `apt.gtfostudios.com`.
- Replaced all framework utility classes and `.ui-*` / `--color-*` tokens with standalone `.scribbly-*` classes, `--scribbly-*` CSS custom properties (`css/scribbly-prose.css`), and `data-scribbly-*` hooks.
- Aligned Semantic GFM alerts to exact GitHub `.markdown-alert-{note,tip,important,warning,caution}` classes and made Semantic embeds framework-free.
- Added optional per-tag custom CSS class overrides (`RenderOptions::class_overrides`) across Rust, C-ABI JSON, PHP FFI, and WASM with zero-cost fast path and HTML-attribute escaping.
- Added quarantined runtime-dispatched SIMD leaf module (`src/simd.rs`: AVX2, SSSE3/SSE2, aarch64 NEON, wasm32 simd128, 64-bit SWAR) with `#[forbid(unsafe_code)]` on all 8 upper modules and dropped the direct `memchr` dependency.
- Refreshed `BENCHMARKS.md` on an idle `x86_64` AVX2 host (135.2 MiB/s CLI, 165.8 MiB/s / 1.75 us `p50` PHP 8.5 FFI).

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
