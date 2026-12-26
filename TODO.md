# Roadmap & TODO

## Planned

- Publish crate to crates.io and PHP bindings to Packagist once `RenderOptions` stabilizes for `v0.4.0`.
- Optional per-tag custom CSS class map overrides inside `RenderOptions` for custom design systems.
- Official CommonMark 0.31.2 + GFM 0.29 JSON spec test harness wired into CI (`cargo test --test spec`).
- Optional streaming `Write` API (`render_markdown_into(&str, &RenderOptions, &mut impl Write)`) to cut Peak RSS even further on 10+ MiB CLI documents.
- Prebuilt GitHub Release binaries (`linux-x86_64`, `linux-aarch64`, `macos-arm64`, `wasm32`).

## Intentionally Out of Scope

- Passing through raw untrusted `<script>` or arbitrary HTML tags (security by construction comes first).
- Pull-in of heavy runtime syntax-highlighting grammars like Tree-sitter or TextMate/Oniguruma regexes (keeps the binary and `.so` under 1 MB and highlighting sub-millisecond).
- Built-in caching layer inside Rust (callers should layer APCu, Redis, or in-memory caches at the application boundary).
