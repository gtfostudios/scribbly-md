# Roadmap & TODO

## Planned

- Configurable HTML class-name map in `RenderOptions` so callers can swap out default utility classes for custom CSS frameworks without post-processing.
- Optional CLI binary (`scribbly-md`) for rendering, normalizing, and chunking Markdown files from shell pipelines.
- Publish crate to crates.io and PHP bindings to Packagist once the `RenderOptions` schema stabilizes for `v0.3.0`.
- Dedicated reference CSS stylesheet for `.scribbly-hl-*` syntax highlighting tokens (light and dark WCAG-AA palettes).
- Browser JS loader wrapper for the `wasm32-unknown-unknown` target alongside a live demo page.

## Intentionally Out of Scope

- Passing through raw untrusted `<script>` or arbitrary HTML tags (security by construction comes first).
- Pull-in of heavy runtime syntax-highlighting grammars like Tree-sitter or TextMate regexes (keeps the `.so` under 1 MB and latency sub-millisecond).
- Built-in caching layer inside Rust (callers should layer APCu, Redis, or in-memory caches at the application boundary).
