# Install & Integration Guide

## 1. Build from Source

Requires Rust 1.82+ (`rustup` or system toolchain).

```bash
git clone https://github.com/gtfostudios/scribbly-md.git
cd scribbly-md
cargo build --release
```

This produces:

- Linux: `target/release/libscribbly_md.so`
- macOS: `target/release/libscribbly_md.dylib`
- Windows: `target/release/scribbly_md.dll`

Install the shared library and C header system-wide (Linux):

```bash
sudo install -m 0755 target/release/libscribbly_md.so /usr/local/lib/libscribbly_md.so
sudo install -m 0644 include/scribbly_md.h /usr/local/include/scribbly_md.h
sudo ldconfig
```

## 2. Rust Dependency (`rlib`)

Add `scribbly-md` to your `Cargo.toml`:

```toml
[dependencies]
scribbly-md = { git = "https://github.com/gtfostudios/scribbly-md" }
```

## 3. PHP 8.2+ FFI Integration (`bindings/php/`)

The PHP wrapper in `bindings/php/` requires `ext-ffi` and `ext-json`, with zero Composer dependencies.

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

## 4. WebAssembly (`wasm32-unknown-unknown`)

`scribbly-md` exports a zero-dependency WASM ABI (`scribbly_md_wasm_*`) when compiled for `wasm32`:

```bash
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
```

## 5. Rollback

Because the C ABI is versioned (`scribbly_md_abi_version() == 2`) and has no PHP-version-specific headers, rolling back is replacing `/usr/local/lib/libscribbly_md.so` with the previous artifact and reloading `php-fpm`.
