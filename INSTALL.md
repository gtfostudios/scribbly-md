# Install & Integration Guide

## 1. Build from Source

Requires Rust 1.82+ (`rustup` or system toolchain).

```bash
git clone https://github.com/gtfostudios/scribbly-md.git
cd scribbly-md
cargo build --release
```

This produces:

- CLI binary: `target/release/scribbly-md` (901 KiB `arm64` / 932 KiB `amd64`)
- Shared library: `target/release/libscribbly_md.so` (Linux, 965 KiB `arm64` / 1,005 KiB `amd64`), `.dylib` (macOS), or `scribbly_md.dll` (Windows)

Install system-wide on Linux:

```bash
sudo install -m 0755 target/release/scribbly-md /usr/local/bin/scribbly-md
sudo install -m 0755 target/release/libscribbly_md.so /usr/local/lib/libscribbly_md.so
sudo install -m 0644 include/scribbly_md.h /usr/local/include/scribbly_md.h
sudo ldconfig
```

## 2. Rust Dependency (`rlib` via crates.io)

Add `scribbly-md` from [crates.io](https://crates.io/crates/scribbly-md):

```bash
cargo add scribbly-md
```

Or in `Cargo.toml`:

```toml
[dependencies]
scribbly-md = "0.6"
```

## 3. PHP 8.2+ FFI Integration (`gtfostudios/scribbly-md` via Packagist)

The PHP wrapper requires `ext-ffi` and `ext-json`, with zero Composer dependencies. Install via [Packagist](https://packagist.org/packages/gtfostudios/scribbly-md):

```bash
composer require gtfostudios/scribbly-md
```

### Development / CLI

Set `SCRIBBLY_MD_LIB` or call `Markdown::configure()`:

```bash
SCRIBBLY_MD_LIB=/usr/local/lib/libscribbly_md.so php bindings/php/tests/smoke.php
```

### Production PHP-FPM (`ffi.preload`, Recommended)

Keep `ffi.enable = preload` in `php.ini` so arbitrary runtime `FFI::cdef()` stays disabled in web workers, and preload `scribbly-md` once in the PHP-FPM master process:

1. Copy `bindings/php/scribbly_md_preload.h.example` to `/etc/php/8.5/scribbly_md_preload.h` (verify `FFI_LIB` points to `/usr/local/lib/libscribbly_md.so`).
2. Add `-d ffi.preload=/etc/php/8.5/scribbly_md_preload.h` to your `php-fpm` systemd drop-in or set `ffi.preload` in `php.ini`.
3. If using AppArmor on Ubuntu/Debian, allow read + mmap on the shared library:
   `/usr/local/lib/libscribbly_md.so mr,`
4. Reload `php-fpm`. `Scribbly\Md\Markdown` will automatically use `FFI::scope('scribbly_md')`.

## 4. Reference CSS (`css/scribbly-hl.css` & `css/scribbly-prose.css`)

Include [`css/scribbly-hl.css`](css/scribbly-hl.css) to style syntax-highlighting tokens (`.scribbly-hl-kw`, `.scribbly-hl-str`, `.scribbly-hl-com`, `.scribbly-hl-num`, `.scribbly-hl-fn`, `.scribbly-hl-type`, and `.scribbly-hl-attr`) with zero client JavaScript. If you opt into `output_style: 'utility'` (or want default light/dark styling for `.scribbly-spoiler`, `.scribbly-embed-*`, and `.markdown-alert-*`), also include [`css/scribbly-prose.css`](css/scribbly-prose.css), which defines standalone WCAG-AA `--scribbly-*` custom properties and styles every `.scribbly-*` element with zero CSS framework dependencies.

## 5. WebAssembly (`wasm32-unknown-unknown` + SIMD128)

`scribbly-md` exports a zero-dependency WASM ABI (`scribbly_md_wasm_*`) and ships a browser ES module loader at [`bindings/wasm/scribbly-md.js`](bindings/wasm/scribbly-md.js) that reuses a persistent linear-memory input buffer across calls (call `md.dispose()` when tearing down). Prebuilt `scribbly-md-v<ver>-wasm32.tar.gz` bundles (both baseline `scribbly_md.wasm` ~504 KiB and `scribbly_md_simd128.wasm` ~507 KiB, plus JS loader and CSS stylesheets) are attached to [GitHub Releases](https://github.com/gtfostudios/scribbly-md/releases), or build from source:

```bash
rustup target add wasm32-unknown-unknown
# Enable WebAssembly SIMD128 (supported in Chrome, Firefox, Safari, Node, Deno) for 2x to 4x faster scanning:
RUSTFLAGS="-C target-feature=+simd128" cargo build --release --lib --target wasm32-unknown-unknown
```

## 6. Rollback

Because the C ABI is versioned (`scribbly_md_abi_version() == 5`) and has no PHP-version-specific headers, rolling back is replacing `/usr/local/lib/libscribbly_md.so` with the previous artifact and reloading `php-fpm`. (Note: `v0.5.0` bumped the ABI from `4` to `5` and switched bit 0 from `SEMANTIC` to `UTILITY`, so keep the PHP wrapper and `.so` matched on the same release.)
