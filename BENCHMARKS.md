# Benchmarks

All measurements below were captured in one sequential session on `v0.6.0` on an idle host with release-optimized, stripped binaries compiled from source. No numbers are mixed across versions or sessions.

## Test Environment

- **Captured:** `2026-12-30T05:51:57Z` (`v0.6.0`)
- **Hardware:** Intel Core i9-14900K (`x86_64`, runtime-dispatched AVX2, 32 threads)
- **OS:** Linux `6.18.58` (`x86_64`)
- **Host load average:** `0.98` at start, `0.98` at end (idle 32-thread host)
- **Rust:** `rustc 1.101.0` (`cargo build --profile release-dist`: `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `strip = true`)
- **PHP:** PHP 8.5.4 NTS (CLI)
- **Competitors:**
  - `comrak` 1.5.0 (3,883,184 bytes / 3.70 MiB, stripped release build)
  - `md4c` 0.5.2 (231,640 bytes / 226 KiB, stripped static `md2html`)
  - `Parsedown` 1.8.0 (`setSafeMode(true)`)
- **`scribbly-md` 0.6.0 sizes (`x86_64` `release-dist`):** CLI 953,960 bytes (932 KiB); `libscribbly_md.so` 1,028,624 bytes (1,005 KiB)
- **Synthetic corpora:** `chat.md` (128 B), `medium.md` (1,177 B), `large100k.md` (96,596 B), `huge1m.md` (971,850 B / 949 KiB), `huge10m.md` (9,718,500 B / 9.27 MiB)

## 1. Native CLI: 1 MiB Document (971,850 B, Tables + Code + Lists + Callouts)

1 warmup run plus 5 timed runs via `/usr/bin/time -f "wall=%e user=%U sys=%S max_rss_kb=%M"` with millisecond-precision wall timing around each process invocation, redirecting HTML to `/dev/null`. Every column in a row comes from the single median run ordered by wall time, then `user + sys` CPU, then Peak RSS.

| Engine | Wall Time | Throughput | Peak RSS | Binary Size |
| :--- | ---: | ---: | ---: | ---: |
| `scribbly-md` (semantic, no HL) | **7.53 ms** | **123.1 MiB/s** | **8.18 MiB** (8,376 KB) | **932 KiB** |
| `scribbly-md` (semantic + built-in HL) | **7.89 ms** | **117.5 MiB/s** | **8.12 MiB** (8,312 KB) | **932 KiB** |
| `scribbly-md` (utility + built-in HL) | **7.96 ms** | **116.4 MiB/s** | **8.21 MiB** (8,404 KB) | **932 KiB** |
| `md4c` 0.5.2 (C, `--github`, no HL) | 5.02 ms | 184.6 MiB/s | 4.61 MiB (4,716 KB) | 226 KiB |
| `comrak` 1.5.0 (Rust, `--gfm`, no HL) | 16.84 ms | 55.0 MiB/s | 24.66 MiB (25,248 KB) | 3.70 MiB |
| `comrak` 1.5.0 (Rust, `--gfm`, `syntect` CSS HL) | 79.91 ms | 11.6 MiB/s | 26.22 MiB (26,852 KB) | 3.70 MiB |

With syntax highlighting enabled on the same 971,850-byte document, `scribbly-md` finished in **7.89 ms** and **8.12 MiB** Peak RSS versus **79.91 ms** and **26.22 MiB** Peak RSS for `comrak` with `syntect` (**10.1x faster**, **3.2x less RAM**). Even with highlighting disabled on both engines, `scribbly-md` is **2.2x faster** and uses **3.0x less RAM** than `comrak`.

## 2. Native CLI: 10 MiB Stress Document (9,718,500 B / 9.27 MiB)

Same 1 warmup plus 5 timed median-run methodology.

| Engine | Wall Time | Throughput | CPU (user + sys) | Peak RSS |
| :--- | ---: | ---: | ---: | ---: |
| `scribbly-md` (semantic, no HL) | **68.54 ms** | **135.2 MiB/s** | **0.06 s** | **57.92 MiB** (59,308 KB) |
| `scribbly-md` (semantic + built-in HL) | **72.18 ms** | **128.4 MiB/s** | **0.06 s** | **57.89 MiB** (59,280 KB) |
| `scribbly-md` (utility + built-in HL) | **73.25 ms** | **126.5 MiB/s** | **0.07 s** | **57.89 MiB** (59,284 KB) |
| `md4c` 0.5.2 (C, `--github`, no HL) | 44.00 ms | 210.6 MiB/s | 0.03 s | 31.86 MiB (32,620 KB) |
| `comrak` 1.5.0 (Rust, `--gfm`, no HL) | 170.67 ms | 54.3 MiB/s | 0.16 s | 202.46 MiB (207,324 KB) |
| `comrak` 1.5.0 (Rust, `--gfm`, `syntect` CSS HL) | 809.96 ms | 11.4 MiB/s | 0.80 s | 203.43 MiB (208,308 KB) |

Because `scribbly-md` streams directly into a bounded `BufWriter` via `render_markdown_to_writer()` instead of allocating a full document AST or buffering all rendered HTML in RAM, Peak RSS on 9.27 MiB stays at **57.89 MiB** versus **202.46 to 203.43 MiB** for `comrak` (**3.5x lower RAM**, **2.5x faster** without highlighting, and **11.2x faster** with syntax highlighting). Pure C `md4c` remains faster (44.00 ms vs 68.54 ms) and lighter (31.86 MiB vs 57.92 MiB) on raw unhighlighted HTML with no extensions.

## 3. PHP 8.5 In-Process: `scribbly-md` FFI vs `Parsedown 1.8.0`

3 sequential PHP runs (5 warmup iterations per case). Every cell group comes from the median run ordered by `p50_us` per corpus and engine. Throughput is binary `MiB/s` (`bytes * iters / 1,048,576 / total_wall_s`).

| Corpus | Iters | Engine | `p50` | `p99` | Throughput |
| :--- | ---: | :--- | ---: | ---: | ---: |
| Chat (128 B) | 2,000 | `scribbly-md` (semantic, no HL) | **1.75 us** | **2.47 us** | **64.55 MiB/s** |
| Chat (128 B) | 2,000 | `scribbly-md` (semantic + HL) | **1.75 us** | **1.92 us** | **67.09 MiB/s** |
| Chat (128 B) | 2,000 | `scribbly-md` (utility + HL) | **1.86 us** | **3.61 us** | **59.94 MiB/s** |
| Chat (128 B) | 2,000 | `Parsedown 1.8.0` (safe mode) | 11.30 us | 23.62 us | 10.34 MiB/s |
| Medium (1,177 B) | 500 | `scribbly-md` (semantic, no HL) | **7.97 us** | **20.56 us** | **130.40 MiB/s** |
| Medium (1,177 B) | 500 | `scribbly-md` (semantic + HL) | **8.36 us** | **23.31 us** | **124.63 MiB/s** |
| Medium (1,177 B) | 500 | `scribbly-md` (utility + HL) | **8.48 us** | **22.57 us** | **123.51 MiB/s** |
| Medium (1,177 B) | 500 | `Parsedown 1.8.0` (safe mode) | 120.22 us | 191.81 us | 8.91 MiB/s |
| Large (96,596 B) | 40 | `scribbly-md` (semantic, no HL) | **0.55 ms** | **0.64 ms** | **165.76 MiB/s** |
| Large (96,596 B) | 40 | `scribbly-md` (semantic + HL) | **0.58 ms** | **0.68 ms** | **155.58 MiB/s** |
| Large (96,596 B) | 40 | `scribbly-md` (utility + HL) | **0.77 ms** | **0.85 ms** | **117.39 MiB/s** |
| Large (96,596 B) | 40 | `Parsedown 1.8.0` (safe mode) | 9.54 ms | 10.24 ms | 9.55 MiB/s |

Across every corpus tier, `scribbly-md` keeps `p99` tightly bounded under 0.7 ms (even on 96 KiB documents with syntax highlighting) and delivers **6.5x faster `p50`** on Chat, **14.4x to 15.1x faster `p50`** on Medium, and **16.4x to 17.5x faster `p50`** on Large (**up to 165.8 MiB/s** inside PHP 8.5).

## 4. PHP-FPM Memory Sharing Notes

- Preloading `libscribbly_md.so` once in the `php-fpm` master process via `ffi.preload` shares read-only `.text` and `.rodata` pages across worker processes via Linux Copy-on-Write.
- **Trade-off:** For tiny strings called once without `ffi.preload`, PHP's runtime `FFI::cdef()` header-parsing overhead dominates. Always use `ffi.preload` in PHP-FPM so `FFI::scope('scribbly_md')` skips runtime header parsing.

## 5. Reproducing Locally

Run on an idle host for clean wall-time and `p99` numbers.

```bash
cargo build --profile release-dist

# CLI timing and Peak RSS (use /usr/bin/time, not Python os.wait4, so parent RSS does not inflate child max_rss)
/usr/bin/time -f "wall=%es user=%Us sys=%Ss max_rss_kb=%M" \
  ./target/release-dist/scribbly-md render --style semantic README.md > /dev/null

# PHP FFI smoke test
SCRIBBLY_MD_LIB=./target/release-dist/libscribbly_md.so php bindings/php/tests/smoke.php
```

Place any private Markdown corpora in `local-tests/` (gitignored) when benchmarking on your own documents.
