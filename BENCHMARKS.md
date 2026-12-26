# Benchmarks

All measurements below compare `scribbly-md` (built on `pulldown-cmark` 0.13 with SIMD enabled, compiled as an 837 KB stripped `cdylib`) against a hand-rolled pure-PHP 8.5 regex Markdown parser on the same hardware.

## Test Environment

- **Hardware:** Raspberry Pi 5 (ARM Cortex-A76 `aarch64`, 4 cores)
- **OS:** Ubuntu Linux (`aarch64`)
- **PHP:** PHP 8.5.4 NTS with Zend OPcache JIT and 32 MB APCu
- **Rust Build:** `cargo build --release` with `-C target-cpu=cortex-a76`, `lto = "thin"`, `codegen-units = 1`
- **PHP Integration:** `FFI::scope('scribbly_md')` preloaded via `ffi.preload` (single shared `.so` mapping across FPM workers)

## Single-Core Latency (Microseconds, Lower Is Better)

| Corpus Tier | Input Size | Iterations | Pure PHP p50 | Cold `scribbly-md` p50 (p99) | Cold Speedup | Warm APCu p50 (p99) | Warm Speedup |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| T1: Chat message (bold, spoiler, emoji, link) | 194 B | 2,000 | 22.1 us | **9.9 us** (18.4) | 2.2x | **1.1 us** (1.7) | 20.1x |
| T2: Medium forum post (code, embeds, mentions) | 1,011 B | 500 | 169.5 us | **29.5 us** (98.9) | 5.7x | **3.5 us** (5.0) | 48.4x |
| T3: GFM table stress (4 tables, 80-row grid) | 7,817 B | 250 | 4,209.6 us | **284.4 us** (455.1) | 14.8x | **10.9 us** (28.9) | 386.2x |
| T4: Large OCR doc (36 sections, tables, JSON) | 22,982 B | 60 | 5,312.8 us | **637.3 us** (791.0) | 8.3x | **24.0 us** (37.4) | 221.4x |
| T5: 50-message chat history loop | 10,873 B | 40 | 1,999.0 us | **592.8 us** (835.7) | 3.4x | **58.3 us** (85.3) | 34.3x |
| T6: Adversarial ReDoS + XSS (nested `*`, 120-row table) | 5,435 B | 150 | 2,962.6 us | **244.5 us** (325.0) | 12.1x | **8.6 us** (15.4) | 344.5x |

## Throughput & CPU Time

| Corpus Tier | Pure PHP MB/s | Cold `scribbly-md` MB/s | Warm APCu MB/s | Pure PHP CPU (ms) | Cold CPU (ms) | Warm CPU (ms) |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| T1: Chat message | 8.22 | **17.47** | **139.83** | 45.0 | **21.2** | **2.6** |
| T2: Medium forum post | 5.47 | **27.08** | **246.60** | 88.1 | **16.9** | **2.0** |
| T3: GFM table stress | 1.75 | **24.77** | **626.15** | 1,062.4 | **74.1** | **3.0** |
| T4: Large OCR doc | 4.12 | **33.53** | **906.32** | 318.7 | **39.1** | **1.5** |
| T5: 50-message chat loop | 5.18 | **16.76** | **171.39** | 80.0 | **24.6** | **2.4** |
| T6: Adversarial ReDoS + XSS | 1.75 | **20.00** | **562.80** | 444.6 | **38.0** | **1.4** |
| **Total** | | | | **2,054.8 ms** | **217.2 ms** | **17.3 ms** |

## Multi-Core & Memory Notes

- **4-worker parallel load (~12,000 document parses across 4 Cortex-A76 cores):** Cold Rust FFI finished in 475 ms wall time (versus 2,056.7 ms for a single PHP worker). With APCu warm, 4 concurrent workers finished in 84 ms.
- **PHP-FPM worker memory:** Preloading `libscribbly_md.so` once in the `php-fpm` master process shares read-only `.text` and `.rodata` pages via Linux Copy-on-Write across all child workers, adding ~4 KB of private writable memory per worker.
- **Trade-off:** For tiny 50-byte strings called once without FFI preloading, PHP's `FFI::cdef()` header-parsing overhead dominates. Always use `ffi.preload` in PHP-FPM so `FFI::scope('scribbly_md')` skips runtime header parsing.

## Reproducing Locally

```bash
cargo build --release
SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php
```

Place any private Markdown corpora in `local-tests/` (gitignored) when benchmarking on your own documents.
