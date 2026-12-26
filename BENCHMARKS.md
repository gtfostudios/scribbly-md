# Benchmarks

All measurements below were captured on real hardware with release-optimized binaries compiled from source.

## Test Environment

- **Hardware:** Raspberry Pi 5 (ARM Cortex-A76 `aarch64`, 4 cores)
- **OS:** Ubuntu Linux (`aarch64`)
- **PHP:** PHP 8.5.4 NTS with Zend OPcache JIT
- **Rust Build:** `cargo build --release` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`)
- **Competitors:**
  - `comrak` 1.5.0 (`cargo build --release --bin comrak`)
  - `md4c` 0.5.2 (`gcc -O3 -DNDEBUG`)
  - `Parsedown` 1.7 (`setSafeMode(true)`)

## 1. Native CLI: 1 MiB Document (948 KB, Tables + Code + Lists + Callouts)

Measured with `/usr/bin/time -f "wall=%es user=%Us sys=%Ss max_rss=%M KB"` redirecting HTML to `/dev/null`.

| Engine | Wall Time | User CPU | Sys CPU | Peak RSS | Binary Size |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `scribbly-md` (semantic, no HL) | **0.02 s** | **0.01 s** | 0.00 s | **8.8 MB** | **837 KB** |
| `scribbly-md` (semantic + built-in HL) | **0.02 s** | **0.01 s** | 0.00 s | **7.6 MB** | **837 KB** |
| `scribbly-md` (utility + built-in HL) | **0.02 s** | **0.01 s** | 0.00 s | **14.5 MB** | **837 KB** |
| `md4c` 0.5.2 (C, `--github`, no HL) | 0.01 s | 0.01 s | 0.00 s | 4.9 MB | 268 KB |
| `comrak` 1.5 (Rust, `--gfm`, no HL) | 0.06 s | 0.04 s | 0.01 s | 25.1 MB | 4.2 MB |
| `comrak` 1.5 (Rust, `--gfm`, `syntect` CSS HL) | 0.61 s | 0.59 s | 0.01 s | 28.5 MB | 4.2 MB |

With syntax highlighting enabled on the same 948 KB document, `scribbly-md` finishes in **0.02 s** (`0.01 s` user CPU, `7.6 MB` RSS) versus `0.61 s` (`0.59 s` user CPU, `28.5 MB` RSS) for `comrak` with `syntect`.

## 2. Native CLI: 10 MiB Stress Document (9.5 MB)

| Engine | Wall Time | Throughput | User + Sys CPU | Peak RSS |
| :--- | ---: | ---: | ---: | ---: |
| `scribbly-md` (semantic, no HL) | **0.19 s** | **50.0 MB/s** | 0.19 s | **55.3 MB** |
| `scribbly-md` (semantic + built-in HL) | **0.21 s** | **45.2 MB/s** | 0.20 s | **55.0 MB** |
| `md4c` 0.5.2 (C, `--github`, no HL) | 0.12 s | 79.0 MB/s | 0.11 s | 33.1 MB |
| `comrak` 1.5 (Rust, `--gfm`, no HL) | 0.57 s | 16.7 MB/s | 0.56 s | 201.3 MB |

Because `scribbly-md` streams directly into a bounded 64 KiB `BufWriter` via `render_markdown_to_writer()` instead of allocating a full document AST or buffering the full HTML output in RAM, Peak RSS on a 9.5 MB document stays at **55.0 MB** versus **201.3 MB** for `comrak` (3.6x lower RAM and 3.0x faster).

## 3. PHP 8.5 In-Process: `scribbly-md` FFI vs `Parsedown 1.7`

| Corpus | Iterations | `scribbly-md` (Semantic, no HL) | `scribbly-md` (Semantic + HL) | `scribbly-md` (Utility + HL) | `Parsedown 1.7` (safe) |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Chat (132 B) | 2,000 | **6.8 us** p50 (18.0 MB/s) | **6.8 us** p50 (18.1 MB/s) | **7.0 us** p50 (17.6 MB/s) | 39.0 us p50 (3.2 MB/s) |
| Medium (1.3 KB) | 500 | **27.4 us** p50 (44.5 MB/s) | **31.1 us** p50 (38.5 MB/s) | **31.6 us** p50 (39.0 MB/s) | 372.3 us p50 (3.3 MB/s) |
| Large (94.8 KB) | 40 | **1.69 ms** p50 (54.5 MB/s) | **1.98 ms** p50 (45.9 MB/s) | **2.14 ms** p50 (42.8 MB/s) | 33.90 ms p50 (2.7 MB/s) |

## 4. PHP-FPM Memory Sharing Notes

- Preloading `libscribbly_md.so` once in the `php-fpm` master process via `ffi.preload` shares read-only `.text` and `.rodata` pages across all child workers via Linux Copy-on-Write, adding ~4 KB of private writable memory per worker.
- **Trade-off:** For tiny 50-byte strings called once without `ffi.preload`, PHP's runtime `FFI::cdef()` header-parsing overhead dominates. Always use `ffi.preload` in PHP-FPM so `FFI::scope('scribbly_md')` skips runtime header parsing.

## 5. Reproducing Locally

```bash
cargo build --release

# CLI timing and Peak RSS
/usr/bin/time -f "wall=%es user=%Us sys=%Ss max_rss=%M KB" \
  ./target/release/scribbly-md render --style semantic README.md > /dev/null

# PHP FFI smoke test
SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php
```

Place any private Markdown corpora in `local-tests/` (gitignored) when benchmarking on your own documents.
