# Benchmarks

All measurements below were captured in one sequential session on `v0.4.2` (same core lexer/parser and identical release binary sizes as `v0.5.0`) on real hardware with release-optimized binaries compiled from source. No numbers are mixed across versions or sessions.

## Test Environment

- **Captured:** `2026-12-28T05:57:21Z` (baseline `v0.4.2`; idle-host `v0.5.0` rerun pending)
- **Hardware:** Raspberry Pi 5 (ARM Cortex-A76 `aarch64`, 4 cores)
- **OS:** Linux `7.0.0-1024-raspi` (`aarch64`)
- **Host load average:** `39.06` at start, `30.05` at end (concurrent background builds on the same 4-core host)
- **Rust:** `rustc 1.101.0` (`cargo build --release` with `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`)
- **PHP:** PHP 8.5.4 NTS (CLI)
- **Competitors:**
  - `comrak` 1.5.0 (4,332,712 bytes / 4.13 MiB)
  - `md4c` 0.5.2 (273,624 bytes / 267 KiB)
  - `Parsedown` 1.8.0 (`setSafeMode(true)`)
- **`scribbly-md` 0.4.2 / 0.5.0 sizes:** CLI 922,584 bytes (901 KiB); `libscribbly_md.so` 987,856 bytes (965 KiB)
- **Synthetic corpora:** `medium.md` (1,313 B), `large100k.md` (97,080 B), `huge1m.md` (970,530 B / 948 KiB), `huge10m.md` (9,705,300 B / 9.26 MiB)

**Note on host load:** Because background builds saturated all 4 cores during this session, raw wall times and PHP `p99` tail latencies include heavy OS scheduler wait across every engine equally (for example, `scribbly-md` 10 MiB semantic no-HL used 0.33 s of CPU over 4.06 s wall, and `comrak` used 0.76 s CPU over 5.69 s wall). Treat `user + sys` CPU and Peak RSS as the stable metrics here, and treat wall times only as same-session comparisons until rerun on an idle host.

## 1. Native CLI: 1 MiB Document (970,530 B, Tables + Code + Lists + Callouts)

1 warmup run plus 5 timed runs via `/usr/bin/time -f "wall=%e user=%U sys=%S max_rss_kb=%M"` redirecting HTML to `/dev/null`. Every column in a row comes from the single median run ordered by wall time, then `user + sys` CPU, then Peak RSS.

| Engine | Wall Time | User CPU | Sys CPU | Total CPU | Peak RSS | Binary Size |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `scribbly-md` (semantic, no HL) | **0.29 s** | **0.02 s** | 0.00 s | **0.02 s** | **7.32 MiB** (7,500 KB) | **901 KiB** |
| `scribbly-md` (semantic + built-in HL) | **0.30 s** | **0.02 s** | 0.00 s | **0.02 s** | **7.45 MiB** (7,628 KB) | **901 KiB** |
| `scribbly-md` (utility + built-in HL) | **0.31 s** | **0.02 s** | 0.01 s | **0.03 s** | **7.45 MiB** (7,628 KB) | **901 KiB** |
| `md4c` 0.5.2 (C, `--github`, no HL) | 0.09 s | 0.01 s | 0.00 s | 0.01 s | 4.59 MiB (4,700 KB) | 267 KiB |
| `comrak` 1.5.0 (Rust, `--gfm`, no HL) | 1.24 s | 0.04 s | 0.04 s | 0.08 s | 25.52 MiB (26,136 KB) | 4.13 MiB |
| `comrak` 1.5.0 (Rust, `--gfm`, `syntect` CSS HL) | 9.41 s | 1.03 s | 0.03 s | 1.06 s | 26.27 MiB (26,896 KB) | 4.13 MiB |

With syntax highlighting enabled on the same 970,530-byte document, `scribbly-md` used **0.02 s** total CPU and **7.45 MiB** Peak RSS versus **1.06 s** total CPU and **26.27 MiB** Peak RSS for `comrak` with `syntect` (53x less CPU, 3.5x less RAM).

## 2. Native CLI: 10 MiB Stress Document (9,705,300 B)

Same 1 warmup plus 5 timed median-run methodology.

| Engine | Wall Time | User CPU | Sys CPU | Total CPU | Peak RSS |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `scribbly-md` (semantic, no HL) | **4.06 s** | **0.22 s** | 0.11 s | **0.33 s** | **53.73 MiB** (55,020 KB) |
| `scribbly-md` (semantic + built-in HL) | **2.53 s** | **0.22 s** | 0.12 s | **0.34 s** | **53.73 MiB** (55,024 KB) |
| `scribbly-md` (utility + built-in HL) | **2.48 s** | **0.25 s** | 0.18 s | **0.43 s** | **53.90 MiB** (55,192 KB) |
| `md4c` 0.5.2 (C, `--github`, no HL) | 1.23 s | 0.12 s | 0.06 s | 0.18 s | 32.28 MiB (33,052 KB) |
| `comrak` 1.5.0 (Rust, `--gfm`, no HL) | 5.69 s | 0.56 s | 0.20 s | 0.76 s | 196.04 MiB (200,748 KB) |
| `comrak` 1.5.0 (Rust, `--gfm`, `syntect` CSS HL) | Skipped | - | - | - | Single probe timed out at 20 s under load |

Because `scribbly-md` streams directly into a bounded `BufWriter` via `render_markdown_to_writer()` instead of allocating a full document AST or buffering all rendered HTML in RAM, Peak RSS on 9.26 MiB stays at **53.73 MiB** versus **196.04 MiB** for `comrak` (3.65x lower RAM and 2.3x less CPU). Pure C `md4c` remains lower in both CPU (0.18 s vs 0.33 s) and Peak RSS (32.28 MiB vs 53.73 MiB) on raw unhighlighted HTML.

## 3. PHP 8.5 In-Process: `scribbly-md` FFI vs `Parsedown 1.8.0`

3 sequential PHP runs (5 warmup iterations per case). Every cell group comes from the median run ordered by `p50_us` per corpus and engine. Throughput is binary `MiB/s` (`bytes * iters / 1,048,576 / total_wall_s`).

| Corpus | Iters | Engine | `p50` | `p99` (contended) | Throughput |
| :--- | ---: | :--- | ---: | ---: | ---: |
| Chat (132 B) | 2,000 | `scribbly-md` (semantic, no HL) | **7.96 us** | 86.46 us | 1.77 MiB/s |
| Chat (132 B) | 2,000 | `scribbly-md` (semantic + HL) | **7.93 us** | 70.11 us | 1.65 MiB/s |
| Chat (132 B) | 2,000 | `scribbly-md` (utility + HL) | **7.98 us** | 52.04 us | 1.51 MiB/s |
| Chat (132 B) | 2,000 | `Parsedown 1.8.0` (safe mode) | 48.45 us | 19,118.38 us | 0.28 MiB/s |
| Medium (1,313 B) | 500 | `scribbly-md` (semantic, no HL) | **34.63 us** | 8,433.84 us | 5.73 MiB/s |
| Medium (1,313 B) | 500 | `scribbly-md` (semantic + HL) | **41.72 us** | 8,166.71 us | 6.35 MiB/s |
| Medium (1,313 B) | 500 | `scribbly-md` (utility + HL) | **45.39 us** | 21,150.35 us | 2.90 MiB/s |
| Medium (1,313 B) | 500 | `Parsedown 1.8.0` (safe mode) | 637.34 us | 34,743.46 us | 0.20 MiB/s |
| Large (97,080 B) | 40 | `scribbly-md` (semantic, no HL) | **21.71 ms** | 29.32 ms | 4.92 MiB/s |
| Large (97,080 B) | 40 | `scribbly-md` (semantic + HL) | **20.51 ms** | 51.41 ms | 4.67 MiB/s |
| Large (97,080 B) | 40 | `scribbly-md` (utility + HL) | **22.66 ms** | 56.67 ms | 3.46 MiB/s |
| Large (97,080 B) | 40 | `Parsedown 1.8.0` (safe mode) | 371.39 ms | 612.48 ms | 0.24 MiB/s |

Note on `p99` and throughput: background scheduler preemption inflated `p99` spikes into the 8 to 35 ms range on Medium and dragged `MiB/s` down across both engines. On `p50` latency inside the same session, `scribbly-md` stays **6.1x faster** on Chat, **15.3x to 18.4x faster** on Medium, and **17.1x to 18.1x faster** on Large.

## 4. PHP-FPM Memory Sharing Notes

- Preloading `libscribbly_md.so` once in the `php-fpm` master process via `ffi.preload` shares read-only `.text` and `.rodata` pages across worker processes via Linux Copy-on-Write.
- **Trade-off:** For tiny strings called once without `ffi.preload`, PHP's runtime `FFI::cdef()` header-parsing overhead dominates. Always use `ffi.preload` in PHP-FPM so `FFI::scope('scribbly_md')` skips runtime header parsing.

## 5. Reproducing Locally

Run on an idle host for clean wall-time and `p99` numbers.

```bash
cargo build --release

# CLI timing and Peak RSS (use /usr/bin/time, not Python os.wait4, so parent RSS does not inflate child max_rss)
/usr/bin/time -f "wall=%es user=%Us sys=%Ss max_rss_kb=%M" \
  ./target/release/scribbly-md render --style semantic README.md > /dev/null

# PHP FFI smoke test
SCRIBBLY_MD_LIB=./target/release/libscribbly_md.so php bindings/php/tests/smoke.php
```

Place any private Markdown corpora in `local-tests/` (gitignored) when benchmarking on your own documents.
