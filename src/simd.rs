//! Quarantined runtime-dispatched SIMD byte scanning, nibble-LUT classification, and UTF-8
//! counting kernels (`AVX2`, `SSSE3`/`SSE2`, `aarch64` `NEON`, `wasm32` `simd128`, and
//! zero-unsafe 64-bit `SWAR`).
//!
//! Architectural invariants:
//! - All upper parser, renderer, escaping, highlighting, normalization, and extraction modules
//!   enforce `#[forbid(unsafe_code)]`; hardware intrinsics stay strictly inside this leaf module.
//! - Probes CPU ISA once per process (`OnceLock<CpuCaps>`) and dispatches via
//!   `#[target_feature(enable = "...")]` so distributed binaries never crash with `SIGILL` on
//!   baseline `x86_64` CPUs without AVX/AVX2.

#[cfg(target_arch = "x86_64")]
use std::sync::OnceLock;

/// Cached runtime CPU capability snapshot probed once per process.
#[cfg(target_arch = "x86_64")]
#[derive(Debug, Clone, Copy)]
pub struct CpuCaps {
    pub ssse3: bool,
    pub avx2: bool,
}

#[cfg(target_arch = "x86_64")]
static CPU_CAPS: OnceLock<CpuCaps> = OnceLock::new();

#[cfg(target_arch = "x86_64")]
#[inline]
pub fn cpu_caps() -> &'static CpuCaps {
    CPU_CAPS.get_or_init(|| CpuCaps {
        ssse3: std::arch::is_x86_feature_detected!("ssse3"),
        avx2: std::arch::is_x86_feature_detected!("avx2"),
    })
}

/// Scans `bytes[start..]` for `needle`, returning `bytes.len()` when absent.
#[inline]
#[must_use]
pub fn scan_byte(bytes: &[u8], needle: u8, start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`; bounds checked inside.
            return unsafe { x86_impl::scan_byte_avx2(bytes, needle, start) };
        }
        // SAFETY: `sse2` is baseline on all `x86_64` targets.
        unsafe { x86_impl::scan_byte_sse2(bytes, needle, start) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::scan_byte_neon(bytes, needle, start) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::scan_byte_simd128(bytes, needle, start)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        scan_byte_swar(bytes, needle, start)
    }
}

/// Scans `bytes[start..]` for the next `<` (`0x3C`) byte, returning `bytes.len()` if absent.
#[inline]
#[must_use]
pub fn scan_next_lt(bytes: &[u8], start: usize) -> usize {
    scan_byte(bytes, b'<', start)
}

/// Scans `bytes[start..]` for the earliest occurrence of `a` or `b`, returning `bytes.len()` if absent.
#[inline]
#[must_use]
pub fn scan_any2(bytes: &[u8], a: u8, b: u8, start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`.
            return unsafe { x86_impl::scan_any2_avx2(bytes, a, b, start) };
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { x86_impl::scan_any2_sse2(bytes, a, b, start) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::scan_any2_neon(bytes, a, b, start) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::scan_any2_simd128(bytes, a, b, start)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        scan_any2_swar(bytes, a, b, start)
    }
}

/// Scans `bytes[start..]` for the earliest occurrence of `a`, `b`, or `c`, returning `bytes.len()` if absent.
#[inline]
#[must_use]
pub fn scan_any3(bytes: &[u8], a: u8, b: u8, c: u8, start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`.
            return unsafe { x86_impl::scan_any3_avx2(bytes, a, b, c, start) };
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { x86_impl::scan_any3_sse2(bytes, a, b, c, start) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::scan_any3_neon(bytes, a, b, c, start) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::scan_any3_simd128(bytes, a, b, c, start)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        scan_any3_swar(bytes, a, b, c, start)
    }
}

/// Scans `bytes[start..]` for the earliest occurrence of `a`, `b`, `c`, or `d`, returning `bytes.len()` if absent.
#[inline]
#[must_use]
pub fn scan_any4(bytes: &[u8], a: u8, b: u8, c: u8, d: u8, start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`.
            return unsafe { x86_impl::scan_any4_avx2(bytes, a, b, c, d, start) };
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { x86_impl::scan_any4_sse2(bytes, a, b, c, d, start) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::scan_any4_neon(bytes, a, b, c, d, start) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::scan_any4_simd128(bytes, a, b, c, d, start)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        scan_any4_swar(bytes, a, b, c, d, start)
    }
}

/// Scans `bytes[start..]` for the first byte where `(lo_lut[b & 0x0F] & hi_lut[b >> 4]) != 0`
/// using two-table SIMD nibble shuffle (`vpshufb` AVX2, `pshufb` SSSE3, `vqtbl1q_u8` NEON,
/// `u8x16_swizzle` WASM `simd128`), returning `bytes.len()` when absent.
#[inline]
#[must_use]
pub fn scan_nibble_lut(
    bytes: &[u8],
    lo_lut: &[u8; 16],
    hi_lut: &[u8; 16],
    start: usize,
) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`.
            return unsafe { x86_impl::scan_nibble_lut_avx2(bytes, lo_lut, hi_lut, start) };
        }
        if caps.ssse3 {
            // SAFETY: Cached runtime CPUID verified `ssse3`.
            return unsafe { x86_impl::scan_nibble_lut_ssse3(bytes, lo_lut, hi_lut, start) };
        }
        scan_nibble_lut_scalar(bytes, lo_lut, hi_lut, start)
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::scan_nibble_lut_neon(bytes, lo_lut, hi_lut, start) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::scan_nibble_lut_simd128(bytes, lo_lut, hi_lut, start)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        scan_nibble_lut_scalar(bytes, lo_lut, hi_lut, start)
    }
}

/// Exact two-table nibble LUT for `&`, `<`, `>`, `"`, `'`.
#[cfg(any(
    target_arch = "x86_64",
    target_arch = "aarch64",
    all(target_arch = "wasm32", target_feature = "simd128")
))]
const HTML5_LO_LUT: [u8; 16] = [
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00,
];
#[cfg(any(
    target_arch = "x86_64",
    target_arch = "aarch64",
    all(target_arch = "wasm32", target_feature = "simd128")
))]
const HTML5_HI_LUT: [u8; 16] = [
    0x00, 0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Scans `bytes[start..]` for the next HTML escape byte (`&`, `<`, `>`, `"`, or `'`) in one SIMD pass.
#[inline]
#[must_use]
pub fn scan_html_escape5(bytes: &[u8], start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`.
            return unsafe {
                x86_impl::scan_nibble_lut_avx2(bytes, &HTML5_LO_LUT, &HTML5_HI_LUT, start)
            };
        }
        if caps.ssse3 {
            // SAFETY: Cached runtime CPUID verified `ssse3`.
            return unsafe {
                x86_impl::scan_nibble_lut_ssse3(bytes, &HTML5_LO_LUT, &HTML5_HI_LUT, start)
            };
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { x86_impl::scan_html_escape5_sse2(bytes, start) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::scan_nibble_lut_neon(bytes, &HTML5_LO_LUT, &HTML5_HI_LUT, start) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::scan_nibble_lut_simd128(bytes, &HTML5_LO_LUT, &HTML5_HI_LUT, start)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        scan_html_escape5_scalar(bytes, start)
    }
}

/// Exact two-table nibble LUT for bytes NOT allowed verbatim in CommonMark `href="..."`.
const HREF_UNSAFE_LO_LUT: [u8; 16] = [
    0x13, 0x01, 0x03, 0x01, 0x01, 0x01, 0x03, 0x03, 0x01, 0x01, 0x01, 0x29, 0x2D, 0x29, 0x05, 0x21,
];
const HREF_UNSAFE_HI_LUT: [u8; 16] = [
    0x01, 0x01, 0x02, 0x04, 0x00, 0x08, 0x10, 0x20, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
];

/// Scans `bytes[start..]` for the first byte requiring percent-encoding or HTML escaping in `href`.
#[inline]
#[must_use]
pub fn scan_unsafe_href(bytes: &[u8], start: usize) -> usize {
    scan_nibble_lut(bytes, &HREF_UNSAFE_LO_LUT, &HREF_UNSAFE_HI_LUT, start)
}

/// Scans `bytes[start..]` for the first byte that is non-ASCII (`>= 0x80`) or equals `needle`.
#[inline]
#[must_use]
pub fn scan_non_ascii_or_byte(bytes: &[u8], needle: u8, start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`.
            return unsafe { x86_impl::scan_non_ascii_or_byte_avx2(bytes, needle, start) };
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { x86_impl::scan_non_ascii_or_byte_sse2(bytes, needle, start) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::scan_non_ascii_or_byte_neon(bytes, needle, start) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::scan_non_ascii_or_byte_simd128(bytes, needle, start)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        scan_non_ascii_or_byte_swar(bytes, needle, start)
    }
}

/// Finds the first occurrence of `needle` inside `haystack` using Mula's 2-byte SIMD pre-filter.
#[inline]
#[must_use]
pub fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let nlen = needle.len();
    if nlen == 0 {
        return Some(0);
    }
    if nlen > haystack.len() {
        return None;
    }
    if nlen == 1 {
        let pos = scan_byte(haystack, needle[0], 0);
        return (pos < haystack.len()).then_some(pos);
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 && haystack.len() >= nlen + 32 {
            // SAFETY: Cached runtime CPUID verified `avx2`; bounds checked inside.
            return unsafe { x86_impl::find_subslice_avx2(haystack, needle) };
        }
        if haystack.len() >= nlen + 16 {
            // SAFETY: `sse2` is baseline on `x86_64`; bounds checked inside.
            return unsafe { x86_impl::find_subslice_sse2(haystack, needle) };
        }
        find_subslice_scalar(haystack, needle)
    }
    #[cfg(target_arch = "aarch64")]
    {
        if haystack.len() >= nlen + 16 {
            // SAFETY: `neon` is baseline on `aarch64`; bounds checked inside.
            return unsafe { arm_impl::find_subslice_neon(haystack, needle) };
        }
        find_subslice_scalar(haystack, needle)
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        if haystack.len() >= nlen + 16 {
            return wasm_impl::find_subslice_simd128(haystack, needle);
        }
        find_subslice_scalar(haystack, needle)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        find_subslice_scalar(haystack, needle)
    }
}

/// Counts UTF-8 Unicode scalar values (`(b & 0xC0) != 0x80`) in a valid UTF-8 byte slice.
#[inline]
#[must_use]
pub fn count_utf8_chars(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Cached runtime CPUID verified `avx2`.
            return unsafe { x86_impl::count_utf8_chars_avx2(bytes) };
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { x86_impl::count_utf8_chars_sse2(bytes) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `neon` is baseline on `aarch64`.
        unsafe { arm_impl::count_utf8_chars_neon(bytes) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_impl::count_utf8_chars_simd128(bytes)
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        count_utf8_chars_swar(bytes)
    }
}

// ============================================================================
// Portable 64-bit SWAR & scalar fallbacks (`0` unsafe)
// ============================================================================

#[inline]
#[must_use]
pub fn scan_byte_swar(bytes: &[u8], needle: u8, start: usize) -> usize {
    const LO_MAGIC: u64 = 0x0101_0101_0101_0101;
    const HI_MAGIC: u64 = 0x8080_8080_8080_8080;
    let broadcast = u64::from(needle) * LO_MAGIC;

    let mut i = start;
    while i + 8 <= bytes.len() {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i..i + 8]);
        let word = u64::from_le_bytes(chunk) ^ broadcast;
        let has_zero = (word.wrapping_sub(LO_MAGIC)) & (!word) & HI_MAGIC;
        if has_zero != 0 {
            return i + (has_zero.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < bytes.len() {
        if bytes[i] == needle {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

#[inline]
#[must_use]
pub fn scan_any2_scalar(bytes: &[u8], a: u8, b: u8, start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == a || ch == b {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

#[allow(dead_code)]
#[inline]
#[must_use]
pub fn scan_any2_swar(bytes: &[u8], a: u8, b: u8, start: usize) -> usize {
    const LO_MAGIC: u64 = 0x0101_0101_0101_0101;
    const HI_MAGIC: u64 = 0x8080_8080_8080_8080;
    let ba = u64::from(a) * LO_MAGIC;
    let bb = u64::from(b) * LO_MAGIC;
    let mut i = start;
    while i + 8 <= bytes.len() {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i..i + 8]);
        let word = u64::from_le_bytes(chunk);
        let xa = word ^ ba;
        let xb = word ^ bb;
        let hit = ((xa.wrapping_sub(LO_MAGIC) & !xa) | (xb.wrapping_sub(LO_MAGIC) & !xb)) & HI_MAGIC;
        if hit != 0 {
            return i + (hit.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    scan_any2_scalar(bytes, a, b, i)
}

#[inline]
#[must_use]
pub fn scan_any3_scalar(bytes: &[u8], a: u8, b: u8, c: u8, start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == a || ch == b || ch == c {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

#[allow(dead_code)]
#[inline]
#[must_use]
pub fn scan_any3_swar(bytes: &[u8], a: u8, b: u8, c: u8, start: usize) -> usize {
    const LO_MAGIC: u64 = 0x0101_0101_0101_0101;
    const HI_MAGIC: u64 = 0x8080_8080_8080_8080;
    let ba = u64::from(a) * LO_MAGIC;
    let bb = u64::from(b) * LO_MAGIC;
    let bc = u64::from(c) * LO_MAGIC;
    let mut i = start;
    while i + 8 <= bytes.len() {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i..i + 8]);
        let word = u64::from_le_bytes(chunk);
        let xa = word ^ ba;
        let xb = word ^ bb;
        let xc = word ^ bc;
        let hit = ((xa.wrapping_sub(LO_MAGIC) & !xa)
            | (xb.wrapping_sub(LO_MAGIC) & !xb)
            | (xc.wrapping_sub(LO_MAGIC) & !xc))
            & HI_MAGIC;
        if hit != 0 {
            return i + (hit.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    scan_any3_scalar(bytes, a, b, c, i)
}

#[inline]
#[must_use]
pub fn scan_any4_scalar(bytes: &[u8], a: u8, b: u8, c: u8, d: u8, start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == a || ch == b || ch == c || ch == d {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

#[allow(dead_code)]
#[inline]
#[must_use]
pub fn scan_any4_swar(bytes: &[u8], a: u8, b: u8, c: u8, d: u8, start: usize) -> usize {
    const LO_MAGIC: u64 = 0x0101_0101_0101_0101;
    const HI_MAGIC: u64 = 0x8080_8080_8080_8080;
    let ba = u64::from(a) * LO_MAGIC;
    let bb = u64::from(b) * LO_MAGIC;
    let bc = u64::from(c) * LO_MAGIC;
    let bd = u64::from(d) * LO_MAGIC;
    let mut i = start;
    while i + 8 <= bytes.len() {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i..i + 8]);
        let word = u64::from_le_bytes(chunk);
        let xa = word ^ ba;
        let xb = word ^ bb;
        let xc = word ^ bc;
        let xd = word ^ bd;
        let hit = ((xa.wrapping_sub(LO_MAGIC) & !xa)
            | (xb.wrapping_sub(LO_MAGIC) & !xb)
            | (xc.wrapping_sub(LO_MAGIC) & !xc)
            | (xd.wrapping_sub(LO_MAGIC) & !xd))
            & HI_MAGIC;
        if hit != 0 {
            return i + (hit.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    scan_any4_scalar(bytes, a, b, c, d, i)
}

#[inline]
#[must_use]
pub fn scan_nibble_lut_scalar(
    bytes: &[u8],
    lo_lut: &[u8; 16],
    hi_lut: &[u8; 16],
    start: usize,
) -> usize {
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if (lo_lut[(b & 0x0F) as usize] & hi_lut[(b >> 4) as usize]) != 0 {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

#[allow(dead_code)]
#[inline]
#[must_use]
pub fn scan_html_escape5_scalar(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        if matches!(bytes[i], b'&' | b'<' | b'>' | b'"' | b'\'') {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

#[allow(dead_code)]
#[inline]
#[must_use]
pub fn scan_non_ascii_or_byte_swar(bytes: &[u8], needle: u8, start: usize) -> usize {
    const LO_MAGIC: u64 = 0x0101_0101_0101_0101;
    const HI_MAGIC: u64 = 0x8080_8080_8080_8080;
    let broadcast = u64::from(needle) * LO_MAGIC;

    let mut i = start;
    while i + 8 <= bytes.len() {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i..i + 8]);
        let word = u64::from_le_bytes(chunk);
        let xored = word ^ broadcast;
        let hit = (word & HI_MAGIC) | (xored.wrapping_sub(LO_MAGIC) & !xored & HI_MAGIC);
        if hit != 0 {
            return i + (hit.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < bytes.len() {
        let b = bytes[i];
        if b >= 0x80 || b == needle {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

#[inline]
#[must_use]
pub fn find_subslice_scalar(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let nlen = needle.len();
    if nlen == 0 {
        return Some(0);
    }
    if nlen > haystack.len() {
        return None;
    }
    let first = needle[0];
    let last = needle[nlen - 1];
    let max_start = haystack.len() - nlen;
    let mut i = 0usize;
    while i <= max_start {
        let pos = scan_byte_swar(&haystack[..=max_start], first, i);
        if pos > max_start {
            return None;
        }
        if haystack[pos + nlen - 1] == last && haystack[pos..pos + nlen] == *needle {
            return Some(pos);
        }
        i = pos + 1;
    }
    None
}

#[allow(dead_code)]
#[inline]
#[must_use]
pub fn count_utf8_chars_swar(bytes: &[u8]) -> usize {
    const HI_MAGIC: u64 = 0x8080_8080_8080_8080;
    let mut i = 0usize;
    let mut count = 0usize;
    while i + 8 <= bytes.len() {
        let mut chunk = [0u8; 8];
        chunk.copy_from_slice(&bytes[i..i + 8]);
        let word = u64::from_le_bytes(chunk);
        let cont = (word & HI_MAGIC) & !(word << 1);
        count += 8 - cont.count_ones() as usize;
        i += 8;
    }
    while i < bytes.len() {
        count += usize::from((bytes[i] as i8) >= -64);
        i += 1;
    }
    count
}

// ============================================================================
// x86_64 AVX2 / SSSE3 / SSE2 kernels
// ============================================================================

#[cfg(target_arch = "x86_64")]
mod x86_impl {
    use core::arch::x86_64::*;

    // SAFETY: Caller verified `avx2` via `cpu_caps()`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scan_byte_avx2(bytes: &[u8], needle: u8, start: usize) -> usize {
        let v_needle = _mm256_set1_epi8(needle as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 32 <= len {
            // SAFETY: `i + 32 <= len` guarantees 32 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            let mask = _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk, v_needle)) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 32;
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { scan_byte_sse2(bytes, needle, i) }
    }

    // SAFETY: `sse2` is baseline on `x86_64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scan_byte_sse2(bytes: &[u8], needle: u8, start: usize) -> usize {
        let v_needle = _mm_set1_epi8(needle as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let mask = _mm_movemask_epi8(_mm_cmpeq_epi8(chunk, v_needle)) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        while i < len {
            if bytes[i] == needle {
                return i;
            }
            i += 1;
        }
        len
    }

    // SAFETY: Caller verified `avx2` via `cpu_caps()`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scan_any2_avx2(bytes: &[u8], a: u8, b: u8, start: usize) -> usize {
        let va = _mm256_set1_epi8(a as i8);
        let vb = _mm256_set1_epi8(b as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 32 <= len {
            // SAFETY: `i + 32 <= len` guarantees 32 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            let eq = _mm256_or_si256(_mm256_cmpeq_epi8(chunk, va), _mm256_cmpeq_epi8(chunk, vb));
            let mask = _mm256_movemask_epi8(eq) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 32;
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { scan_any2_sse2(bytes, a, b, i) }
    }

    // SAFETY: `sse2` is baseline on `x86_64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scan_any2_sse2(bytes: &[u8], a: u8, b: u8, start: usize) -> usize {
        let va = _mm_set1_epi8(a as i8);
        let vb = _mm_set1_epi8(b as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let eq = _mm_or_si128(_mm_cmpeq_epi8(chunk, va), _mm_cmpeq_epi8(chunk, vb));
            let mask = _mm_movemask_epi8(eq) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_any2_scalar(bytes, a, b, i)
    }

    // SAFETY: Caller verified `avx2` via `cpu_caps()`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scan_any3_avx2(
        bytes: &[u8],
        a: u8,
        b: u8,
        c: u8,
        start: usize,
    ) -> usize {
        let va = _mm256_set1_epi8(a as i8);
        let vb = _mm256_set1_epi8(b as i8);
        let vc = _mm256_set1_epi8(c as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 32 <= len {
            // SAFETY: `i + 32 <= len` guarantees 32 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            let eq = _mm256_or_si256(
                _mm256_or_si256(_mm256_cmpeq_epi8(chunk, va), _mm256_cmpeq_epi8(chunk, vb)),
                _mm256_cmpeq_epi8(chunk, vc),
            );
            let mask = _mm256_movemask_epi8(eq) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 32;
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { scan_any3_sse2(bytes, a, b, c, i) }
    }

    // SAFETY: `sse2` is baseline on `x86_64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scan_any3_sse2(
        bytes: &[u8],
        a: u8,
        b: u8,
        c: u8,
        start: usize,
    ) -> usize {
        let va = _mm_set1_epi8(a as i8);
        let vb = _mm_set1_epi8(b as i8);
        let vc = _mm_set1_epi8(c as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let eq = _mm_or_si128(
                _mm_or_si128(_mm_cmpeq_epi8(chunk, va), _mm_cmpeq_epi8(chunk, vb)),
                _mm_cmpeq_epi8(chunk, vc),
            );
            let mask = _mm_movemask_epi8(eq) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_any3_scalar(bytes, a, b, c, i)
    }

    // SAFETY: Caller verified `avx2` via `cpu_caps()`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scan_any4_avx2(
        bytes: &[u8],
        a: u8,
        b: u8,
        c: u8,
        d: u8,
        start: usize,
    ) -> usize {
        let va = _mm256_set1_epi8(a as i8);
        let vb = _mm256_set1_epi8(b as i8);
        let vc = _mm256_set1_epi8(c as i8);
        let vd = _mm256_set1_epi8(d as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 32 <= len {
            // SAFETY: `i + 32 <= len` guarantees 32 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            let eq_ab = _mm256_or_si256(_mm256_cmpeq_epi8(chunk, va), _mm256_cmpeq_epi8(chunk, vb));
            let eq_cd = _mm256_or_si256(_mm256_cmpeq_epi8(chunk, vc), _mm256_cmpeq_epi8(chunk, vd));
            let mask = _mm256_movemask_epi8(_mm256_or_si256(eq_ab, eq_cd)) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 32;
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { scan_any4_sse2(bytes, a, b, c, d, i) }
    }

    // SAFETY: `sse2` is baseline on `x86_64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scan_any4_sse2(
        bytes: &[u8],
        a: u8,
        b: u8,
        c: u8,
        d: u8,
        start: usize,
    ) -> usize {
        let va = _mm_set1_epi8(a as i8);
        let vb = _mm_set1_epi8(b as i8);
        let vc = _mm_set1_epi8(c as i8);
        let vd = _mm_set1_epi8(d as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let eq_ab = _mm_or_si128(_mm_cmpeq_epi8(chunk, va), _mm_cmpeq_epi8(chunk, vb));
            let eq_cd = _mm_or_si128(_mm_cmpeq_epi8(chunk, vc), _mm_cmpeq_epi8(chunk, vd));
            let mask = _mm_movemask_epi8(_mm_or_si128(eq_ab, eq_cd)) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_any4_scalar(bytes, a, b, c, d, i)
    }

    // SAFETY: Caller verified `avx2` via `cpu_caps()`; LUTs are 16B and loads stay in bounds.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scan_nibble_lut_avx2(
        bytes: &[u8],
        lo_lut: &[u8; 16],
        hi_lut: &[u8; 16],
        start: usize,
    ) -> usize {
        // SAFETY: `lo_lut` and `hi_lut` are fixed 16-byte arrays.
        let lo128 = unsafe { _mm_loadu_si128(lo_lut.as_ptr().cast::<__m128i>()) };
        // SAFETY: `hi_lut` is a fixed 16-byte array.
        let hi128 = unsafe { _mm_loadu_si128(hi_lut.as_ptr().cast::<__m128i>()) };
        let v_lo_tbl = _mm256_broadcastsi128_si256(lo128);
        let v_hi_tbl = _mm256_broadcastsi128_si256(hi128);
        let v_0f = _mm256_set1_epi8(0x0F);
        let v_zero = _mm256_setzero_si256();
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 32 <= len {
            // SAFETY: `i + 32 <= len` guarantees 32 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            let lo = _mm256_and_si256(chunk, v_0f);
            let hi = _mm256_and_si256(_mm256_srli_epi16(chunk, 4), v_0f);
            let bits = _mm256_and_si256(
                _mm256_shuffle_epi8(v_lo_tbl, lo),
                _mm256_shuffle_epi8(v_hi_tbl, hi),
            );
            let eq_zero = _mm256_cmpeq_epi8(bits, v_zero);
            let mask = !(_mm256_movemask_epi8(eq_zero) as u32);
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 32;
        }
        // SAFETY: `avx2` implies `ssse3`.
        unsafe { scan_nibble_lut_ssse3(bytes, lo_lut, hi_lut, i) }
    }

    // SAFETY: Caller verified `ssse3` via `cpu_caps()`; LUTs are 16B and loads stay in bounds.
    #[target_feature(enable = "ssse3")]
    pub(super) unsafe fn scan_nibble_lut_ssse3(
        bytes: &[u8],
        lo_lut: &[u8; 16],
        hi_lut: &[u8; 16],
        start: usize,
    ) -> usize {
        // SAFETY: `lo_lut` is a fixed 16-byte array.
        let v_lo_tbl = unsafe { _mm_loadu_si128(lo_lut.as_ptr().cast::<__m128i>()) };
        // SAFETY: `hi_lut` is a fixed 16-byte array.
        let v_hi_tbl = unsafe { _mm_loadu_si128(hi_lut.as_ptr().cast::<__m128i>()) };
        let v_0f = _mm_set1_epi8(0x0F);
        let v_zero = _mm_setzero_si128();
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let lo = _mm_and_si128(chunk, v_0f);
            let hi = _mm_and_si128(_mm_srli_epi16(chunk, 4), v_0f);
            let bits = _mm_and_si128(_mm_shuffle_epi8(v_lo_tbl, lo), _mm_shuffle_epi8(v_hi_tbl, hi));
            let eq_zero = _mm_cmpeq_epi8(bits, v_zero);
            let mask = (!(_mm_movemask_epi8(eq_zero) as u32)) & 0xFFFF;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_nibble_lut_scalar(bytes, lo_lut, hi_lut, i)
    }

    // SAFETY: `sse2` is baseline on `x86_64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scan_html_escape5_sse2(bytes: &[u8], start: usize) -> usize {
        let v_amp = _mm_set1_epi8(b'&' as i8);
        let v_lt = _mm_set1_epi8(b'<' as i8);
        let v_gt = _mm_set1_epi8(b'>' as i8);
        let v_quot = _mm_set1_epi8(b'"' as i8);
        let v_apos = _mm_set1_epi8(b'\'' as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let m0 = _mm_or_si128(_mm_cmpeq_epi8(chunk, v_amp), _mm_cmpeq_epi8(chunk, v_lt));
            let m1 = _mm_or_si128(_mm_cmpeq_epi8(chunk, v_gt), _mm_cmpeq_epi8(chunk, v_quot));
            let eq = _mm_or_si128(_mm_or_si128(m0, m1), _mm_cmpeq_epi8(chunk, v_apos));
            let mask = _mm_movemask_epi8(eq) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_html_escape5_scalar(bytes, i)
    }

    // SAFETY: Caller verified `avx2` via `cpu_caps()`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scan_non_ascii_or_byte_avx2(
        bytes: &[u8],
        needle: u8,
        start: usize,
    ) -> usize {
        let v_needle = _mm256_set1_epi8(needle as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 32 <= len {
            // SAFETY: `i + 32 <= len` guarantees 32 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            let hit = _mm256_or_si256(chunk, _mm256_cmpeq_epi8(chunk, v_needle));
            let mask = _mm256_movemask_epi8(hit) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 32;
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        unsafe { scan_non_ascii_or_byte_sse2(bytes, needle, i) }
    }

    // SAFETY: `sse2` is baseline on `x86_64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scan_non_ascii_or_byte_sse2(
        bytes: &[u8],
        needle: u8,
        start: usize,
    ) -> usize {
        let v_needle = _mm_set1_epi8(needle as i8);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let hit = _mm_or_si128(chunk, _mm_cmpeq_epi8(chunk, v_needle));
            let mask = _mm_movemask_epi8(hit) as u32;
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        while i < len {
            let b = bytes[i];
            if b >= 0x80 || b == needle {
                return i;
            }
            i += 1;
        }
        len
    }

    // SAFETY: Caller verified `avx2` via `cpu_caps()` and `haystack.len() >= needle.len() + 32`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn find_subslice_avx2(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        let nlen = needle.len();
        let last_off = nlen - 1;
        let v_first = _mm256_set1_epi8(needle[0] as i8);
        let v_last = _mm256_set1_epi8(needle[last_off] as i8);
        let ptr = haystack.as_ptr();
        let limit = haystack.len() - nlen + 1;
        let mut i = 0usize;
        while i + 32 <= limit {
            // SAFETY: `i + 32 <= limit` ensures `i + last_off + 32 <= haystack.len()`.
            let b_first = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            // SAFETY: `i + last_off + 32 <= haystack.len()`.
            let b_last = unsafe { _mm256_loadu_si256(ptr.add(i + last_off).cast::<__m256i>()) };
            let eq = _mm256_and_si256(
                _mm256_cmpeq_epi8(b_first, v_first),
                _mm256_cmpeq_epi8(b_last, v_last),
            );
            let mut mask = _mm256_movemask_epi8(eq) as u32;
            while mask != 0 {
                let bit = mask.trailing_zeros() as usize;
                let pos = i + bit;
                if nlen <= 2 || haystack[pos + 1..pos + last_off] == needle[1..last_off] {
                    return Some(pos);
                }
                mask &= mask - 1;
            }
            i += 32;
        }
        if i < limit {
            // SAFETY: `sse2` is baseline on `x86_64`.
            if let Some(rel) = unsafe { find_subslice_sse2(&haystack[i..], needle) } {
                return Some(i + rel);
            }
        }
        None
    }

    // SAFETY: `sse2` is baseline on `x86_64`; bounds verified before loads.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn find_subslice_sse2(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        let nlen = needle.len();
        if nlen > haystack.len() {
            return None;
        }
        let last_off = nlen - 1;
        let v_first = _mm_set1_epi8(needle[0] as i8);
        let v_last = _mm_set1_epi8(needle[last_off] as i8);
        let ptr = haystack.as_ptr();
        let limit = haystack.len() - nlen + 1;
        let mut i = 0usize;
        while i + 16 <= limit {
            // SAFETY: `i + 16 <= limit` ensures `i + last_off + 16 <= haystack.len()`.
            let b_first = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            // SAFETY: `i + last_off + 16 <= haystack.len()`.
            let b_last = unsafe { _mm_loadu_si128(ptr.add(i + last_off).cast::<__m128i>()) };
            let eq = _mm_and_si128(
                _mm_cmpeq_epi8(b_first, v_first),
                _mm_cmpeq_epi8(b_last, v_last),
            );
            let mut mask = _mm_movemask_epi8(eq) as u32;
            while mask != 0 {
                let bit = mask.trailing_zeros() as usize;
                let pos = i + bit;
                if nlen <= 2 || haystack[pos + 1..pos + last_off] == needle[1..last_off] {
                    return Some(pos);
                }
                mask &= mask - 1;
            }
            i += 16;
        }
        while i < limit {
            if haystack[i] == needle[0]
                && haystack[i + last_off] == needle[last_off]
                && haystack[i..i + nlen] == *needle
            {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    // SAFETY: Caller verified `avx2` via `cpu_caps()`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn count_utf8_chars_avx2(bytes: &[u8]) -> usize {
        let v_thresh = _mm256_set1_epi8(-65);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = 0usize;
        let mut count = 0usize;
        while i + 32 <= len {
            // SAFETY: `i + 32 <= len` guarantees 32 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm256_loadu_si256(ptr.add(i).cast::<__m256i>()) };
            let is_start = _mm256_cmpgt_epi8(chunk, v_thresh);
            count += (_mm256_movemask_epi8(is_start) as u32).count_ones() as usize;
            i += 32;
        }
        // SAFETY: `sse2` is baseline on `x86_64`.
        count + unsafe { count_utf8_chars_sse2(&bytes[i..]) }
    }

    // SAFETY: `sse2` is baseline on `x86_64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn count_utf8_chars_sse2(bytes: &[u8]) -> usize {
        let v_thresh = _mm_set1_epi8(-65);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = 0usize;
        let mut count = 0usize;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { _mm_loadu_si128(ptr.add(i).cast::<__m128i>()) };
            let is_start = _mm_cmpgt_epi8(chunk, v_thresh);
            count += (_mm_movemask_epi8(is_start) as u32).count_ones() as usize;
            i += 16;
        }
        while i < len {
            count += usize::from((bytes[i] as i8) >= -64);
            i += 1;
        }
        count
    }
}

// ============================================================================
// aarch64 NEON kernels
// ============================================================================

#[cfg(target_arch = "aarch64")]
mod arm_impl {
    use core::arch::aarch64::*;

    // SAFETY: `neon` is baseline on `aarch64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn scan_byte_neon(bytes: &[u8], needle: u8, start: usize) -> usize {
        let v_needle = vdupq_n_u8(needle);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { vld1q_u8(ptr.add(i)) };
            let cmp = vceqq_u8(chunk, v_needle);
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(cmp));
            let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(narrow));
            if mask != 0 {
                return i + (mask.trailing_zeros() >> 2) as usize;
            }
            i += 16;
        }
        while i < len {
            if bytes[i] == needle {
                return i;
            }
            i += 1;
        }
        len
    }

    // SAFETY: `neon` is baseline on `aarch64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn scan_any2_neon(bytes: &[u8], a: u8, b: u8, start: usize) -> usize {
        let va = vdupq_n_u8(a);
        let vb = vdupq_n_u8(b);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { vld1q_u8(ptr.add(i)) };
            let cmp = vorrq_u8(vceqq_u8(chunk, va), vceqq_u8(chunk, vb));
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(cmp));
            let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(narrow));
            if mask != 0 {
                return i + (mask.trailing_zeros() >> 2) as usize;
            }
            i += 16;
        }
        super::scan_any2_scalar(bytes, a, b, i)
    }

    // SAFETY: `neon` is baseline on `aarch64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn scan_any3_neon(
        bytes: &[u8],
        a: u8,
        b: u8,
        c: u8,
        start: usize,
    ) -> usize {
        let va = vdupq_n_u8(a);
        let vb = vdupq_n_u8(b);
        let vc = vdupq_n_u8(c);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { vld1q_u8(ptr.add(i)) };
            let cmp = vorrq_u8(
                vorrq_u8(vceqq_u8(chunk, va), vceqq_u8(chunk, vb)),
                vceqq_u8(chunk, vc),
            );
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(cmp));
            let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(narrow));
            if mask != 0 {
                return i + (mask.trailing_zeros() >> 2) as usize;
            }
            i += 16;
        }
        super::scan_any3_scalar(bytes, a, b, c, i)
    }

    // SAFETY: `neon` is baseline on `aarch64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn scan_any4_neon(
        bytes: &[u8],
        a: u8,
        b: u8,
        c: u8,
        d: u8,
        start: usize,
    ) -> usize {
        let va = vdupq_n_u8(a);
        let vb = vdupq_n_u8(b);
        let vc = vdupq_n_u8(c);
        let vd = vdupq_n_u8(d);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { vld1q_u8(ptr.add(i)) };
            let cmp_ab = vorrq_u8(vceqq_u8(chunk, va), vceqq_u8(chunk, vb));
            let cmp_cd = vorrq_u8(vceqq_u8(chunk, vc), vceqq_u8(chunk, vd));
            let cmp = vorrq_u8(cmp_ab, cmp_cd);
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(cmp));
            let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(narrow));
            if mask != 0 {
                return i + (mask.trailing_zeros() >> 2) as usize;
            }
            i += 16;
        }
        super::scan_any4_scalar(bytes, a, b, c, d, i)
    }

    // SAFETY: `neon` is baseline on `aarch64`; LUTs are 16B and loads stay in bounds.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn scan_nibble_lut_neon(
        bytes: &[u8],
        lo_lut: &[u8; 16],
        hi_lut: &[u8; 16],
        start: usize,
    ) -> usize {
        // SAFETY: `lo_lut` is a fixed 16-byte array.
        let v_lo_tbl = unsafe { vld1q_u8(lo_lut.as_ptr()) };
        // SAFETY: `hi_lut` is a fixed 16-byte array.
        let v_hi_tbl = unsafe { vld1q_u8(hi_lut.as_ptr()) };
        let v_0f = vdupq_n_u8(0x0F);
        let v_zero = vdupq_n_u8(0);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { vld1q_u8(ptr.add(i)) };
            let lo = vandq_u8(chunk, v_0f);
            let hi = vshrq_n_u8::<4>(chunk);
            let bits = vandq_u8(vqtbl1q_u8(v_lo_tbl, lo), vqtbl1q_u8(v_hi_tbl, hi));
            let cmp = vcgtq_u8(bits, v_zero);
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(cmp));
            let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(narrow));
            if mask != 0 {
                return i + (mask.trailing_zeros() >> 2) as usize;
            }
            i += 16;
        }
        super::scan_nibble_lut_scalar(bytes, lo_lut, hi_lut, i)
    }

    // SAFETY: `neon` is baseline on `aarch64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn scan_non_ascii_or_byte_neon(
        bytes: &[u8],
        needle: u8,
        start: usize,
    ) -> usize {
        let v_needle = vdupq_n_u8(needle);
        let v_80 = vdupq_n_u8(0x80);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
            let chunk = unsafe { vld1q_u8(ptr.add(i)) };
            let cmp = vorrq_u8(vcgeq_u8(chunk, v_80), vceqq_u8(chunk, v_needle));
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(cmp));
            let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(narrow));
            if mask != 0 {
                return i + (mask.trailing_zeros() >> 2) as usize;
            }
            i += 16;
        }
        while i < len {
            let b = bytes[i];
            if b >= 0x80 || b == needle {
                return i;
            }
            i += 1;
        }
        len
    }

    // SAFETY: `neon` is baseline on `aarch64`; caller ensures `haystack.len() >= needle.len() + 16`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn find_subslice_neon(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        let nlen = needle.len();
        let last_off = nlen - 1;
        let v_first = vdupq_n_u8(needle[0]);
        let v_last = vdupq_n_u8(needle[last_off]);
        let ptr = haystack.as_ptr();
        let limit = haystack.len() - nlen + 1;
        let mut i = 0usize;
        while i + 16 <= limit {
            // SAFETY: `i + 16 <= limit` ensures `i + last_off + 16 <= haystack.len()`.
            let b_first = unsafe { vld1q_u8(ptr.add(i)) };
            // SAFETY: `i + last_off + 16 <= haystack.len()`.
            let b_last = unsafe { vld1q_u8(ptr.add(i + last_off)) };
            let cmp = vandq_u8(vceqq_u8(b_first, v_first), vceqq_u8(b_last, v_last));
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(cmp));
            let mut mask = vget_lane_u64::<0>(vreinterpret_u64_u8(narrow));
            while mask != 0 {
                let bit = (mask.trailing_zeros() >> 2) as usize;
                let pos = i + bit;
                if nlen <= 2 || haystack[pos + 1..pos + last_off] == needle[1..last_off] {
                    return Some(pos);
                }
                mask &= !(0xFu64 << (bit * 4));
            }
            i += 16;
        }
        while i < limit {
            if haystack[i] == needle[0]
                && haystack[i + last_off] == needle[last_off]
                && haystack[i..i + nlen] == *needle
            {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    // SAFETY: `neon` is baseline on `aarch64`; all loads stay within `bytes[..len]`.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn count_utf8_chars_neon(bytes: &[u8]) -> usize {
        let v_thresh = vdupq_n_s8(-65);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = 0usize;
        let mut total = 0usize;
        while i + 16 <= len {
            let mut acc = vdupq_n_u8(0);
            let mut batch = 0usize;
            while batch < 255 && i + 16 <= len {
                // SAFETY: `i + 16 <= len` guarantees 16 readable bytes at `ptr.add(i)`.
                let chunk = unsafe { vld1q_u8(ptr.add(i)) };
                let is_start = vcgtq_s8(vreinterpretq_s8_u8(chunk), v_thresh);
                acc = vsubq_u8(acc, is_start);
                i += 16;
                batch += 1;
            }
            total += vaddlvq_u8(acc) as usize;
        }
        while i < len {
            total += usize::from((bytes[i] as i8) >= -64);
            i += 1;
        }
        total
    }
}

// ============================================================================
// wasm32 simd128 kernels
// ============================================================================

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
mod wasm_impl {
    use core::arch::wasm32::*;

    #[inline]
    pub(super) fn scan_byte_simd128(bytes: &[u8], needle: u8, start: usize) -> usize {
        let v_needle = u8x16_splat(needle);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes.
            let chunk = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            let mask = u8x16_bitmask(u8x16_eq(chunk, v_needle));
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_byte_swar(bytes, needle, i)
    }

    #[inline]
    pub(super) fn scan_any2_simd128(bytes: &[u8], a: u8, b: u8, start: usize) -> usize {
        let va = u8x16_splat(a);
        let vb = u8x16_splat(b);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes.
            let chunk = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            let mask = u8x16_bitmask(v128_or(u8x16_eq(chunk, va), u8x16_eq(chunk, vb)));
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_any2_scalar(bytes, a, b, i)
    }

    #[inline]
    pub(super) fn scan_any3_simd128(bytes: &[u8], a: u8, b: u8, c: u8, start: usize) -> usize {
        let va = u8x16_splat(a);
        let vb = u8x16_splat(b);
        let vc = u8x16_splat(c);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes.
            let chunk = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            let eq = v128_or(
                v128_or(u8x16_eq(chunk, va), u8x16_eq(chunk, vb)),
                u8x16_eq(chunk, vc),
            );
            let mask = u8x16_bitmask(eq);
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_any3_scalar(bytes, a, b, c, i)
    }

    #[inline]
    pub(super) fn scan_any4_simd128(
        bytes: &[u8],
        a: u8,
        b: u8,
        c: u8,
        d: u8,
        start: usize,
    ) -> usize {
        let va = u8x16_splat(a);
        let vb = u8x16_splat(b);
        let vc = u8x16_splat(c);
        let vd = u8x16_splat(d);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes.
            let chunk = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            let eq_ab = v128_or(u8x16_eq(chunk, va), u8x16_eq(chunk, vb));
            let eq_cd = v128_or(u8x16_eq(chunk, vc), u8x16_eq(chunk, vd));
            let mask = u8x16_bitmask(v128_or(eq_ab, eq_cd));
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_any4_scalar(bytes, a, b, c, d, i)
    }

    #[inline]
    pub(super) fn scan_nibble_lut_simd128(
        bytes: &[u8],
        lo_lut: &[u8; 16],
        hi_lut: &[u8; 16],
        start: usize,
    ) -> usize {
        // SAFETY: 16-byte fixed arrays.
        let v_lo_tbl = unsafe { v128_load(lo_lut.as_ptr().cast::<v128>()) };
        let v_hi_tbl = unsafe { v128_load(hi_lut.as_ptr().cast::<v128>()) };
        let v_0f = u8x16_splat(0x0F);
        let v_zero = u8x16_splat(0);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes.
            let chunk = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            let lo = v128_and(chunk, v_0f);
            let hi = u8x16_shr(chunk, 4);
            let bits = v128_and(u8x16_swizzle(v_lo_tbl, lo), u8x16_swizzle(v_hi_tbl, hi));
            let mask = u8x16_bitmask(u8x16_ne(bits, v_zero));
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_nibble_lut_scalar(bytes, lo_lut, hi_lut, i)
    }

    #[inline]
    pub(super) fn scan_non_ascii_or_byte_simd128(bytes: &[u8], needle: u8, start: usize) -> usize {
        let v_needle = u8x16_splat(needle);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = start;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes.
            let chunk = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            let mask = u8x16_bitmask(v128_or(chunk, u8x16_eq(chunk, v_needle)));
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        super::scan_non_ascii_or_byte_swar(bytes, needle, i)
    }

    #[inline]
    pub(super) fn find_subslice_simd128(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        let nlen = needle.len();
        let last_off = nlen - 1;
        let v_first = u8x16_splat(needle[0]);
        let v_last = u8x16_splat(needle[last_off]);
        let ptr = haystack.as_ptr();
        let limit = haystack.len() - nlen + 1;
        let mut i = 0usize;
        while i + 16 <= limit {
            // SAFETY: `i + 16 <= limit` ensures `i + last_off + 16 <= haystack.len()`.
            let b_first = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            let b_last = unsafe { v128_load(ptr.add(i + last_off).cast::<v128>()) };
            let mut mask = u8x16_bitmask(v128_and(
                u8x16_eq(b_first, v_first),
                u8x16_eq(b_last, v_last),
            )) as u32;
            while mask != 0 {
                let bit = mask.trailing_zeros() as usize;
                let pos = i + bit;
                if nlen <= 2 || haystack[pos + 1..pos + last_off] == needle[1..last_off] {
                    return Some(pos);
                }
                mask &= mask - 1;
            }
            i += 16;
        }
        super::find_subslice_scalar(&haystack[i..], needle).map(|rel| i + rel)
    }

    #[inline]
    pub(super) fn count_utf8_chars_simd128(bytes: &[u8]) -> usize {
        let v_thresh = i8x16_splat(-65);
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        let mut i = 0usize;
        let mut count = 0usize;
        while i + 16 <= len {
            // SAFETY: `i + 16 <= len` guarantees 16 readable bytes.
            let chunk = unsafe { v128_load(ptr.add(i).cast::<v128>()) };
            count += i8x16_bitmask(i8x16_gt(chunk, v_thresh)).count_ones() as usize;
            i += 16;
        }
        count + super::count_utf8_chars_swar(&bytes[i..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simd_scanners_match_scalar_and_swar_across_alignments() {
        let mut buf = vec![b'x'; 213];
        for &pos in &[0usize, 1, 7, 15, 16, 31, 32, 63, 64, 130, 212] {
            for (ch_idx, &ch) in b"|:@[".iter().enumerate() {
                buf.fill(b'x');
                buf[pos] = ch;
                for start in [0, pos.saturating_sub(33), pos.saturating_sub(1), pos] {
                    assert_eq!(scan_byte(&buf, ch, start), pos);
                    assert_eq!(scan_byte_swar(&buf, ch, start), pos);
                    assert_eq!(scan_any4(&buf, b'|', b':', b'@', b'[', start), pos);
                    assert_eq!(scan_any4_swar(&buf, b'|', b':', b'@', b'[', start), pos);
                    if ch_idx < 3 {
                        assert_eq!(scan_any3(&buf, b'|', b':', b'@', start), pos);
                        assert_eq!(scan_any3_swar(&buf, b'|', b':', b'@', start), pos);
                    }
                    if ch_idx < 2 {
                        assert_eq!(scan_any2(&buf, b'|', b':', start), pos);
                        assert_eq!(scan_any2_swar(&buf, b'|', b':', start), pos);
                    }
                }
                assert_eq!(scan_any4(&buf, b'|', b':', b'@', b'[', pos + 1), buf.len());
            }
        }
    }

    #[test]
    fn html5_and_href_luts_match_scalar_for_all_256_bytes() {
        for b in 0u8..=255 {
            let mut buf = vec![b'a'; 71];
            buf[35] = b;
            let expect_html5 = scan_html_escape5_scalar(&buf, 0);
            assert_eq!(scan_html_escape5(&buf, 0), expect_html5, "byte {b:#04x}");

            let expect_href =
                scan_nibble_lut_scalar(&buf, &HREF_UNSAFE_LO_LUT, &HREF_UNSAFE_HI_LUT, 0);
            assert_eq!(scan_unsafe_href(&buf, 0), expect_href, "href byte {b:#04x}");

            let expect_na = scan_non_ascii_or_byte_swar(&buf, b'\r', 0);
            assert_eq!(
                scan_non_ascii_or_byte(&buf, b'\r', 0),
                expect_na,
                "non-ascii/cr byte {b:#04x}"
            );

            #[cfg(target_arch = "x86_64")]
            // SAFETY: `sse2` is baseline on `x86_64`, and `ssse3` is guarded by `cpu_caps().ssse3`.
            unsafe {
                assert_eq!(x86_impl::scan_html_escape5_sse2(&buf, 0), expect_html5);
                if cpu_caps().ssse3 {
                    assert_eq!(
                        x86_impl::scan_nibble_lut_ssse3(&buf, &HTML5_LO_LUT, &HTML5_HI_LUT, 0),
                        expect_html5
                    );
                    assert_eq!(
                        x86_impl::scan_nibble_lut_ssse3(
                            &buf,
                            &HREF_UNSAFE_LO_LUT,
                            &HREF_UNSAFE_HI_LUT,
                            0
                        ),
                        expect_href
                    );
                }
            }
        }
    }

    #[test]
    fn find_subslice_and_count_utf8_chars_match_scalar() {
        let mut hay = vec![b'a'; 197];
        hay[77..79].copy_from_slice(b"||");
        hay[140..143].copy_from_slice(b"-->");
        assert_eq!(find_subslice(&hay, b"||"), Some(77));
        assert_eq!(find_subslice(&hay, b"-->"), Some(140));
        assert_eq!(find_subslice(&hay, b"*/"), None);

        let sample = "Hello café 🦀 日本語 naïve — test\n".repeat(37);
        assert_eq!(count_utf8_chars(sample.as_bytes()), sample.chars().count());
        assert_eq!(
            count_utf8_chars_swar(sample.as_bytes()),
            sample.chars().count()
        );
    }
}
