# scribbly-md PHP 8.2+ FFI Bindings

Zero-dependency PHP 8.2 to 8.5 FFI wrapper (`Scribbly\Md\Markdown`) backed by `libscribbly_md.{so,dylib,dll}` (`SCRIBBLY_MD_ABI_VERSION = 4`).

## Setup

```bash
cargo build --release
sudo install -m 0755 target/release/libscribbly_md.so /usr/local/lib/libscribbly_md.so
```

For zero-overhead PHP-FPM preloading (recommended in production so `ffi.enable = preload` stays locked down):

1. Copy `scribbly_md_preload.h.example` to `/etc/php/8.5/scribbly_md_preload.h` (adjust the `FFI_LIB` path if needed).
2. Add `-d ffi.preload=/etc/php/8.5/scribbly_md_preload.h` to your `php-fpm` unit or `php.ini`.
3. `Scribbly\Md\Markdown` will automatically resolve `FFI::scope('scribbly_md')` first before falling back to `FFI::cdef()`.

## Methods

- `Markdown::render(string $markdown, array $options = []): ?string` (uses zero-JSON `scribbly_md_render_flags` bitmask fast path automatically when `mentions` is empty)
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
