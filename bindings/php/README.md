# scribbly-md PHP 8.2+ FFI Bindings

Zero-dependency PHP 8.2 to 8.5 FFI wrapper (`Scribbly\Md\Markdown`) backed by `libscribbly_md.{so,dylib,dll}` (`SCRIBBLY_MD_ABI_VERSION = 5`).

## Setup

Install the PHP bindings via [Packagist](https://packagist.org/packages/gtfostudios/scribbly-md):

```bash
composer require gtfostudios/scribbly-md
```

Install the native library via APT (`apt.gtfostudios.com`), GitHub Releases, or build from source:

```bash
cargo build --release
sudo install -m 0755 target/release/libscribbly_md.so /usr/local/lib/libscribbly_md.so
```

For zero-overhead PHP-FPM preloading (recommended in production so `ffi.enable = preload` stays locked down):

1. Copy `scribbly_md_preload.h.example` to `/etc/php/8.5/scribbly_md_preload.h` (adjust the `FFI_LIB` path if needed).
2. Add `-d ffi.preload=/etc/php/8.5/scribbly_md_preload.h` to your `php-fpm` unit or `php.ini`.
3. `Scribbly\Md\Markdown` automatically resolves `FFI::scope('scribbly_md')` first before falling back to `FFI::cdef()`.

## Defaults (`v0.6.0`)

`Markdown::render($md)` uses the zero-JSON `scribbly_md_render_flags` bitmask fast path with Practical GFM + Docs defaults:

- `output_style`: `'semantic'` (pass `'utility'` for standalone `.scribbly-*` markup paired with `css/scribbly-prose.css`)
- `soft_breaks`: `false`
- `auto_embeds`: `false`
- `autolink_urls`: `true`
- `syntax_highlight`: `true`
- `heading_ids`: `true`
- `frontmatter`: `true`
- `spoilers`: `true`
- `emoji_shortcodes`: `true`
- `allow_local_images`: `false`
- `allow_external_images`: `false`

When `mentions`, `image_host_allowlist`, `local_image_prefixes`, or `class_overrides` is non-empty, `render()` falls back to the JSON `scribbly_md_render` entrypoint automatically.

### Custom Design-System Class Overrides

Pass `class_overrides` (`array<string, string>`) to attach or replace CSS classes on specific elements (`h1`..`h6`, `p`, `blockquote`, `callout`, `callout_note`..`callout_caution`, `callout_title`, `callout_body`, `code_inline`, `code_block`, `code_header`, `code_pre`, `table_wrap`, `table`, `thead_row`, `tr`, `th`, `td`, `link`, `wikilink`, `mention`, `spoiler`, `list_ul`, `list_ol`, `list_item`, `task_item`, `em`, `strong`, `del`, `hr`, `footnote_ref`, `footnote_def`, `figure`, `image`, `embed_youtube`, `embed_x`). All values are HTML-attribute-escaped; an empty string `""` suppresses the default class.

```php
$html = Markdown::render($doc, [
    'class_overrides' => [
        'h1' => 'text-3xl font-bold',
        'link' => 'underline text-blue-600',
    ],
]);
```

## Methods

- `Markdown::render(string $markdown, array $options = []): ?string`
- `Markdown::highlightRanges(string $lang, string $code): ?array`
- `Markdown::frontmatter(string $markdown): ?array`
- `Markdown::plainText(string $markdown): ?string`
- `Markdown::toc(string $markdown): ?array`
- `Markdown::normalize(string $markdown): ?string`
- `Markdown::chunks(string $markdown, int $maxChars = 1200): ?array`

## Smoke Test

```bash
SCRIBBLY_MD_LIB=../../target/release/libscribbly_md.so php tests/smoke.php
```
