//! Zero-JS, zero-regex server-side syntax highlighter for fenced code blocks.
//! Emits theme-safe `.scribbly-hl-*` semantic token spans (defined in `css/scribbly-hl.css`)
//! so code blocks stay WCAG-AA compliant across dark and light themes.
//!
//! Hardware & branch-prediction optimizations:
//! - 256-entry `LEX_CLASS` jump table replaces per-byte branch chains in hot code lexing.
//! - SIMD `scan_byte` / `scan_any2` / `scan_any3` / `scan_next_lt` / `find_subslice` accelerate
//!   strings, comments, and HTML markup scanning.
//! - Guaranteed-ASCII-safe tokens (`kw`, `fn`, `type`, `num`, `$var`) bypass HTML entity scanning.

use serde::Serialize;

use crate::escape::push_escaped_text;
use crate::simd::{find_subslice, scan_any2, scan_any3, scan_byte, scan_next_lt};

/// A single syntax-highlighted token range (`[start, end)` UTF-8 byte offsets in `code`)
/// for use with the browser CSS Custom Highlight API (`CSS.highlights` / `::highlight(...)`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HighlightRange {
    pub start: usize,
    pub end: usize,
    pub kind: &'static str,
}

/// Sink receiving byte spans from the syntax lexer so HTML rendering and range extraction
/// share one lexer pass with zero intermediate HTML allocation or re-parsing.
trait HighlightSink {
    fn push_plain(&mut self, start: usize, end: usize);
    /// Emit a token whose bytes may contain `&`, `<`, or `>` (strings, comments, JSON keys).
    fn push_token(&mut self, kind: &'static str, start: usize, end: usize);
    /// Emit a token statically guaranteed free of `&`, `<`, and `>` (identifiers, numbers, `$var`).
    fn push_token_safe(&mut self, kind: &'static str, start: usize, end: usize);
}

struct HtmlSink<'a> {
    out: &'a mut String,
    code: &'a str,
}

impl HighlightSink for HtmlSink<'_> {
    #[inline]
    fn push_plain(&mut self, start: usize, end: usize) {
        if end > start {
            push_escaped_text(self.out, &self.code[start..end]);
        }
    }

    #[inline]
    fn push_token(&mut self, kind: &'static str, start: usize, end: usize) {
        if end > start {
            self.out.push_str("<span class=\"scribbly-hl-");
            self.out.push_str(kind);
            self.out.push_str("\">");
            push_escaped_text(self.out, &self.code[start..end]);
            self.out.push_str("</span>");
        }
    }

    #[inline]
    fn push_token_safe(&mut self, kind: &'static str, start: usize, end: usize) {
        if end > start {
            self.out.push_str("<span class=\"scribbly-hl-");
            self.out.push_str(kind);
            self.out.push_str("\">");
            self.out.push_str(&self.code[start..end]);
            self.out.push_str("</span>");
        }
    }
}

struct RangeSink {
    ranges: Vec<HighlightRange>,
}

impl HighlightSink for RangeSink {
    #[inline]
    fn push_plain(&mut self, _start: usize, _end: usize) {}

    #[inline]
    fn push_token(&mut self, kind: &'static str, start: usize, end: usize) {
        if end > start {
            self.ranges.push(HighlightRange { start, end, kind });
        }
    }

    #[inline]
    fn push_token_safe(&mut self, kind: &'static str, start: usize, end: usize) {
        self.push_token(kind, start, end);
    }
}

/// Extract token byte ranges for `code` in `lang_raw` (zero DOM `<span>` bloat).
pub fn highlight_ranges(lang_raw: &str, code: &str) -> Vec<HighlightRange> {
    let lang = classify_lang(lang_raw);
    if lang == Lang::Plain || code.len() > MAX_HIGHLIGHT_BYTES || code.is_empty() {
        return Vec::new();
    }
    let mut sink = RangeSink { ranges: Vec::new() };
    dispatch_highlight(&mut sink, lang, code);
    sink.ranges
}

/// Skip highlighting above 64 KiB to guarantee sub-millisecond worst-case latency on minified dumps.
const MAX_HIGHLIGHT_BYTES: usize = 65_536;

/// 256-entry first-byte lexer class LUT for branchless token dispatch in `highlight_code`.
const CLS_OTHER: u8 = 0;
const CLS_IDENT: u8 = 1; // A-Z, a-z, _
const CLS_DIGIT: u8 = 2; // 0-9
const CLS_QUOTE: u8 = 3; // ", ', `
const CLS_SLASH: u8 = 4; // /
const CLS_HASH: u8 = 5; // #
const CLS_DASH: u8 = 6; // -
const CLS_DOLLAR: u8 = 7; // $

const LEX_CLASS: [u8; 256] = {
    let mut t = [CLS_OTHER; 256];
    let mut b = b'A';
    while b <= b'Z' {
        t[b as usize] = CLS_IDENT;
        b += 1;
    }
    let mut b = b'a';
    while b <= b'z' {
        t[b as usize] = CLS_IDENT;
        b += 1;
    }
    t[b'_' as usize] = CLS_IDENT;
    let mut b = b'0';
    while b <= b'9' {
        t[b as usize] = CLS_DIGIT;
        b += 1;
    }
    t[b'"' as usize] = CLS_QUOTE;
    t[b'\'' as usize] = CLS_QUOTE;
    t[b'`' as usize] = CLS_QUOTE;
    t[b'/' as usize] = CLS_SLASH;
    t[b'#' as usize] = CLS_HASH;
    t[b'-' as usize] = CLS_DASH;
    t[b'$' as usize] = CLS_DOLLAR;
    t
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Php,
    Rust,
    Js,
    Json,
    Sql,
    Bash,
    Python,
    CStyle,
    Html,
    Css,
    YamlToml,
    Plain,
}

fn classify_lang(lang: &str) -> Lang {
    let b = lang.as_bytes();
    if b.len() > 12 || b.is_empty() {
        return Lang::Plain;
    }
    let mut lower = [0u8; 12];
    for (dst, &src) in lower.iter_mut().zip(b.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    match &lower[..b.len()] {
        b"php" => Lang::Php,
        b"rust" | b"rs" => Lang::Rust,
        b"js" | b"javascript" | b"ts" | b"typescript" | b"jsx" | b"tsx" | b"mjs" | b"cjs" => {
            Lang::Js
        }
        b"json" | b"jsonc" => Lang::Json,
        b"sql" | b"mysql" | b"mariadb" | b"sqlite" | b"pgsql" => Lang::Sql,
        b"bash" | b"sh" | b"zsh" | b"shell" | b"console" => Lang::Bash,
        b"python" | b"py" => Lang::Python,
        b"c" | b"cpp" | b"c++" | b"cc" | b"h" | b"hpp" | b"csharp" | b"c#" | b"cs" | b"java"
        | b"kotlin" | b"kt" | b"go" | b"swift" | b"dart" => Lang::CStyle,
        b"html" | b"xml" | b"svg" | b"phtml" | b"xhtml" => Lang::Html,
        b"css" | b"scss" => Lang::Css,
        b"yaml" | b"yml" | b"toml" | b"ini" | b"conf" => Lang::YamlToml,
        _ => Lang::Plain,
    }
}

/// Write HTML-escaped, syntax-highlighted tokens into `out`.
pub fn push_highlighted(out: &mut String, lang_raw: &str, code: &str) {
    let lang = classify_lang(lang_raw);
    if lang == Lang::Plain || code.len() > MAX_HIGHLIGHT_BYTES || code.is_empty() {
        push_escaped_text(out, code);
        return;
    }

    let mut sink = HtmlSink { out, code };
    dispatch_highlight(&mut sink, lang, code);
}

fn dispatch_highlight<S: HighlightSink>(sink: &mut S, lang: Lang, code: &str) {
    match lang {
        Lang::Html => highlight_html(sink, code),
        Lang::Json => highlight_json(sink, code),
        Lang::Css => highlight_css(sink, code),
        _ => highlight_code(sink, lang, code),
    }
}

fn highlight_json<S: HighlightSink>(sink: &mut S, code: &str) {
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'"' {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            i += 1;
            while i < len {
                let hit = scan_any2(bytes, b'"', b'\\', i);
                if hit >= len {
                    i = len;
                    break;
                }
                if bytes[hit] == b'\\' {
                    i = (hit + 2).min(len);
                } else {
                    i = hit + 1;
                    break;
                }
            }
            // Look ahead past spaces for `:` to distinguish JSON keys from string values
            let mut k = i;
            while k < len && matches!(bytes[k], b' ' | b'\t') {
                k += 1;
            }
            let kind = if k < len && bytes[k] == b':' {
                "attr"
            } else {
                "str"
            };
            sink.push_token(kind, start, i);
            plain_start = i;
            continue;
        }
        if b.is_ascii_digit() || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit()) {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            sink.push_token_safe("num", start, i);
            plain_start = i;
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < len && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            if matches!(&bytes[start..i], b"true" | b"false" | b"null") {
                if start > plain_start {
                    sink.push_plain(plain_start, start);
                }
                sink.push_token_safe("kw", start, i);
                plain_start = i;
            }
            continue;
        }
        i += 1;
    }

    if plain_start < len {
        sink.push_plain(plain_start, len);
    }
}

fn highlight_html<S: HighlightSink>(sink: &mut S, code: &str) {
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut i = scan_next_lt(bytes, 0);
    let mut plain_start = 0usize;

    while i < len {
        // HTML comment: <!-- ... -->
        if i + 4 <= len && &bytes[i..i + 4] == b"<!--" {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            if let Some(rel) = find_subslice(&bytes[i + 4..], b"-->") {
                i = i + 4 + rel + 3;
            } else {
                i = len;
            }
            sink.push_token("com", start, i);
            plain_start = i;
            i = scan_next_lt(bytes, i);
            continue;
        }

        // Tag: <tag attr="val">
        if i + 1 < len
            && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'/' || bytes[i + 1] == b'!')
        {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let mut j = i + 1;
            if j < len && (bytes[j] == b'/' || bytes[j] == b'!') {
                j += 1;
            }
            sink.push_plain(i, j);
            let tag_start = j;
            while j < len
                && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'_' | b':'))
            {
                j += 1;
            }
            if j > tag_start {
                sink.push_token_safe("kw", tag_start, j);
            }

            // Highlight attributes & quoted values until `>`
            let mut inner_plain = j;
            while j < len && bytes[j] != b'>' {
                let c = bytes[j];
                if c == b'"' || c == b'\'' {
                    if j > inner_plain {
                        sink.push_plain(inner_plain, j);
                    }
                    let q = c;
                    let s_start = j;
                    let close = scan_byte(bytes, q, j + 1);
                    j = if close < len { close + 1 } else { len };
                    sink.push_token("str", s_start, j);
                    inner_plain = j;
                    continue;
                }
                if c.is_ascii_alphabetic() || c == b'@' || c == b':' {
                    let a_start = j;
                    while j < len
                        && (bytes[j].is_ascii_alphanumeric()
                            || matches!(bytes[j], b'-' | b'_' | b':' | b'@' | b'.'))
                    {
                        j += 1;
                    }
                    if a_start > inner_plain {
                        sink.push_plain(inner_plain, a_start);
                    }
                    sink.push_token_safe("attr", a_start, j);
                    inner_plain = j;
                    continue;
                }
                j += 1;
            }
            if j < len && bytes[j] == b'>' {
                j += 1;
            }
            if j > inner_plain {
                sink.push_plain(inner_plain, j);
            }
            i = j;
            plain_start = i;
            i = scan_next_lt(bytes, i);
            continue;
        }
        i = scan_next_lt(bytes, i + 1);
    }

    if plain_start < len {
        sink.push_plain(plain_start, len);
    }
}

fn highlight_css<S: HighlightSink>(sink: &mut S, code: &str) {
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            if let Some(rel) = find_subslice(&bytes[i + 2..], b"*/") {
                i = i + 2 + rel + 2;
            } else {
                i = len;
            }
            sink.push_token("com", start, i);
            plain_start = i;
            continue;
        }
        if b == b'"' || b == b'\'' {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            i = scan_quoted(bytes, i, b);
            sink.push_token("str", start, i);
            plain_start = i;
            continue;
        }
        if b == b'@' && i + 1 < len && bytes[i + 1].is_ascii_alphabetic() {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
                i += 1;
            }
            sink.push_token_safe("kw", start, i);
            plain_start = i;
            continue;
        }
        if b == b'#' && i + 3 < len && bytes[i + 1].is_ascii_hexdigit() {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            i += 1;
            while i < len && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            sink.push_token_safe("num", start, i);
            plain_start = i;
            continue;
        }
        if b.is_ascii_digit() {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if prev_ok {
                if i > plain_start {
                    sink.push_plain(plain_start, i);
                }
                let start = i;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'%'))
                {
                    i += 1;
                }
                sink.push_token_safe("num", start, i);
                plain_start = i;
                continue;
            }
        }
        i += 1;
    }

    if plain_start < len {
        sink.push_plain(plain_start, len);
    }
}

fn highlight_code<S: HighlightSink>(sink: &mut S, lang: Lang, code: &str) {
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    let supports_slash_com = matches!(lang, Lang::Php | Lang::Rust | Lang::Js | Lang::CStyle);
    let supports_hash_com = matches!(lang, Lang::Php | Lang::Bash | Lang::Python | Lang::YamlToml);
    let supports_dash_com = matches!(lang, Lang::Sql);
    let supports_backtick_str = matches!(lang, Lang::Js | Lang::Bash | Lang::Sql);

    while i < len {
        let b = bytes[i];
        match LEX_CLASS[b as usize] {
            CLS_OTHER => {
                i += 1;
            }
            // 1. Identifiers -> keyword, function call, or PascalCase type (all guaranteed HTML-safe)
            CLS_IDENT => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let wb = &bytes[start..i];
                let kind = if is_keyword(lang, wb) {
                    Some("kw")
                } else if i < len && bytes[i] == b'(' {
                    Some("fn")
                } else if wb.len() >= 2
                    && wb[0].is_ascii_uppercase()
                    && wb.iter().any(|c| c.is_ascii_lowercase())
                {
                    Some("type")
                } else if lang == Lang::YamlToml && i < len && bytes[i] == b':' {
                    Some("attr")
                } else {
                    None
                };

                if let Some(k) = kind {
                    if start > plain_start {
                        sink.push_plain(plain_start, start);
                    }
                    sink.push_token_safe(k, start, i);
                    plain_start = i;
                }
            }
            // 2. Numeric literals (guaranteed HTML-safe)
            CLS_DIGIT => {
                let prev_ok =
                    i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
                if prev_ok {
                    if i > plain_start {
                        sink.push_plain(plain_start, i);
                    }
                    let start = i;
                    if b == b'0' && i + 1 < len && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B')
                    {
                        i += 2;
                        while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                            i += 1;
                        }
                    } else {
                        while i < len
                            && (bytes[i].is_ascii_digit() || matches!(bytes[i], b'.' | b'_'))
                        {
                            i += 1;
                        }
                    }
                    sink.push_token_safe("num", start, i);
                    plain_start = i;
                } else {
                    i += 1;
                }
            }
            // 3. String / char literals (`"..."`, `'...'`, or backticks)
            CLS_QUOTE => {
                if b == b'"'
                    || (b == b'\'' && lang != Lang::Rust)
                    || (b == b'`' && supports_backtick_str)
                {
                    if i > plain_start {
                        sink.push_plain(plain_start, i);
                    }
                    let start = i;
                    i = scan_quoted(bytes, i, b);
                    sink.push_token("str", start, i);
                    plain_start = i;
                } else if lang == Lang::Rust && b == b'\'' && i + 2 < len {
                    // Rust char literal `'a'` / `'\n'` (don't confuse with lifetime `'a`)
                    let next = bytes[i + 1];
                    if next == b'\\' && i + 3 < len && bytes[i + 3] == b'\'' {
                        if i > plain_start {
                            sink.push_plain(plain_start, i);
                        }
                        sink.push_token("str", i, i + 4);
                        i += 4;
                        plain_start = i;
                    } else if next != b'\'' && bytes[i + 2] == b'\'' {
                        if i > plain_start {
                            sink.push_plain(plain_start, i);
                        }
                        sink.push_token("str", i, i + 3);
                        i += 3;
                        plain_start = i;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            // 4. Slash comments (`//` and `/* ... */`)
            CLS_SLASH => {
                if supports_slash_com && i + 1 < len {
                    let next = bytes[i + 1];
                    if next == b'/' {
                        if i > plain_start {
                            sink.push_plain(plain_start, i);
                        }
                        let start = i;
                        i = scan_byte(bytes, b'\n', i + 2);
                        sink.push_token("com", start, i);
                        plain_start = i;
                    } else if next == b'*' {
                        if i > plain_start {
                            sink.push_plain(plain_start, i);
                        }
                        let start = i;
                        if let Some(rel) = find_subslice(&bytes[i + 2..], b"*/") {
                            i = i + 2 + rel + 2;
                        } else {
                            i = len;
                        }
                        sink.push_token("com", start, i);
                        plain_start = i;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            // 5. Hash line comments (`#`) in PHP/Bash/Python/YAML
            CLS_HASH => {
                if supports_hash_com && !(lang == Lang::Php && i + 1 < len && bytes[i + 1] == b'[')
                {
                    if i > plain_start {
                        sink.push_plain(plain_start, i);
                    }
                    let start = i;
                    i = scan_byte(bytes, b'\n', i + 1);
                    sink.push_token("com", start, i);
                    plain_start = i;
                } else {
                    i += 1;
                }
            }
            // 6. SQL `--` line comments
            CLS_DASH => {
                if supports_dash_com && i + 1 < len && bytes[i + 1] == b'-' {
                    if i > plain_start {
                        sink.push_plain(plain_start, i);
                    }
                    let start = i;
                    i = scan_byte(bytes, b'\n', i + 2);
                    sink.push_token("com", start, i);
                    plain_start = i;
                } else {
                    i += 1;
                }
            }
            // 7. PHP / Bash `$variable` (guaranteed HTML-safe)
            CLS_DOLLAR
                if matches!(lang, Lang::Php | Lang::Bash)
                    && i + 1 < len
                    && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_') =>
            {
                if i > plain_start {
                    sink.push_plain(plain_start, i);
                }
                let start = i;
                i += 2;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                sink.push_token_safe("attr", start, i);
                plain_start = i;
            }
            _ => {
                i += 1;
            }
        }
    }

    if plain_start < len {
        sink.push_plain(plain_start, len);
    }
}

/// SIMD-accelerated quoted literal scanner skipping clean string interior at memory bandwidth.
#[inline]
fn scan_quoted(bytes: &[u8], start: usize, quote: u8) -> usize {
    let len = bytes.len();
    let mut i = start + 1;
    if quote == b'`' {
        while i < len {
            let hit = scan_any2(bytes, b'`', b'\\', i);
            if hit >= len {
                return len;
            }
            if bytes[hit] == b'\\' {
                i = (hit + 2).min(len);
            } else {
                return hit + 1;
            }
        }
        len
    } else {
        while i < len {
            let hit = scan_any3(bytes, quote, b'\\', b'\n', i);
            if hit >= len {
                return len;
            }
            let b = bytes[hit];
            if b == b'\\' {
                i = (hit + 2).min(len);
            } else if b == quote {
                return hit + 1;
            } else {
                return hit;
            }
        }
        len
    }
}

/// Length-bucketed byte-slice keyword lookup (avoids linear scans on non-keyword identifiers).
#[inline]
fn is_keyword(lang: Lang, word: &[u8]) -> bool {
    let wlen = word.len();
    if !(2..=12).contains(&wlen) {
        return false;
    }
    match lang {
        Lang::Php => match wlen {
            2 => matches!(word, b"fn" | b"if" | b"as" | b"do"),
            3 => matches!(word, b"use" | b"for" | b"try" | b"new" | b"int"),
            4 => matches!(
                word,
                b"enum"
                    | b"else"
                    | b"case"
                    | b"echo"
                    | b"true"
                    | b"null"
                    | b"bool"
                    | b"void"
                    | b"self"
            ),
            5 => matches!(
                word,
                b"class"
                    | b"trait"
                    | b"final"
                    | b"const"
                    | b"match"
                    | b"while"
                    | b"break"
                    | b"catch"
                    | b"throw"
                    | b"false"
                    | b"array"
                    | b"float"
                    | b"mixed"
            ),
            6 => matches!(
                word,
                b"public" | b"static" | b"return" | b"elseif" | b"switch" | b"string" | b"parent"
            ),
            7 => matches!(
                word,
                b"declare" | b"extends" | b"private" | b"default" | b"foreach" | b"finally"
            ),
            8 => matches!(word, b"readonly" | b"abstract" | b"function" | b"continue"),
            9 => matches!(word, b"namespace" | b"interface" | b"protected"),
            10 => word == b"implements",
            12 => word == b"strict_types",
            _ => false,
        },
        Lang::Rust => match wlen {
            2 => matches!(word, b"fn" | b"in" | b"if" | b"as" | b"u8" | b"Ok"),
            3 => matches!(
                word,
                b"pub"
                    | b"let"
                    | b"mut"
                    | b"for"
                    | b"use"
                    | b"mod"
                    | b"ref"
                    | b"Err"
                    | b"u16"
                    | b"u32"
                    | b"u64"
                    | b"i32"
                    | b"i64"
                    | b"f32"
                    | b"f64"
                    | b"str"
            ),
            4 => matches!(
                word,
                b"enum"
                    | b"impl"
                    | b"loop"
                    | b"else"
                    | b"self"
                    | b"Self"
                    | b"type"
                    | b"move"
                    | b"true"
                    | b"Some"
                    | b"None"
                    | b"bool"
            ),
            5 => matches!(
                word,
                b"const"
                    | b"trait"
                    | b"while"
                    | b"match"
                    | b"break"
                    | b"crate"
                    | b"super"
                    | b"where"
                    | b"async"
                    | b"await"
                    | b"false"
                    | b"usize"
            ),
            6 => matches!(
                word,
                b"static" | b"struct" | b"return" | b"unsafe" | b"extern"
            ),
            8 => word == b"continue",
            _ => false,
        },
        Lang::Js => match wlen {
            2 => matches!(word, b"if" | b"of" | b"in" | b"do"),
            3 => matches!(word, b"let" | b"var" | b"for" | b"try" | b"new"),
            4 => matches!(
                word,
                b"else" | b"case" | b"from" | b"void" | b"true" | b"null" | b"this" | b"type"
            ),
            5 => matches!(
                word,
                b"const"
                    | b"while"
                    | b"break"
                    | b"catch"
                    | b"throw"
                    | b"class"
                    | b"async"
                    | b"await"
                    | b"false"
            ),
            6 => matches!(
                word,
                b"return" | b"switch" | b"import" | b"export" | b"typeof"
            ),
            7 => matches!(word, b"default" | b"finally" | b"extends"),
            8 => matches!(word, b"function" | b"continue"),
            9 => matches!(word, b"undefined" | b"interface"),
            10 => word == b"instanceof",
            _ => false,
        },
        Lang::Sql => {
            if wlen > 9 {
                return false;
            }
            let mut buf = [0u8; 9];
            for (dst, &src) in buf.iter_mut().zip(word.iter()) {
                *dst = src.to_ascii_uppercase();
            }
            let up = &buf[..wlen];
            match wlen {
                2 => matches!(up, b"ON" | b"AS" | b"OR" | b"IS" | b"IN" | b"BY"),
                3 => matches!(
                    up,
                    b"SET" | b"AND" | b"NOT" | b"ASC" | b"END" | b"KEY" | b"INT"
                ),
                4 => matches!(
                    up,
                    b"FROM"
                        | b"INTO"
                        | b"DROP"
                        | b"JOIN"
                        | b"LEFT"
                        | b"NULL"
                        | b"DESC"
                        | b"CASE"
                        | b"WHEN"
                        | b"THEN"
                        | b"ELSE"
                        | b"TEXT"
                        | b"TRUE"
                ),
                5 => matches!(
                    up,
                    b"WHERE"
                        | b"ALTER"
                        | b"TABLE"
                        | b"INDEX"
                        | b"RIGHT"
                        | b"INNER"
                        | b"OUTER"
                        | b"ORDER"
                        | b"GROUP"
                        | b"LIMIT"
                        | b"UNION"
                        | b"FALSE"
                ),
                6 => matches!(
                    up,
                    b"SELECT"
                        | b"INSERT"
                        | b"VALUES"
                        | b"UPDATE"
                        | b"DELETE"
                        | b"CREATE"
                        | b"HAVING"
                        | b"OFFSET"
                        | b"BIGINT"
                ),
                7 => matches!(up, b"PRIMARY" | b"DEFAULT" | b"VARCHAR" | b"TINYINT"),
                8 => matches!(up, b"DISTINCT" | b"DATETIME"),
                9 => matches!(up, b"RETURNING" | b"TIMESTAMP"),
                _ => false,
            }
        }
        Lang::Bash => match wlen {
            2 => matches!(word, b"if" | b"fi" | b"in" | b"do"),
            3 => matches!(word, b"for" | b"set"),
            4 => matches!(
                word,
                b"then"
                    | b"else"
                    | b"elif"
                    | b"done"
                    | b"case"
                    | b"esac"
                    | b"exit"
                    | b"echo"
                    | b"sudo"
                    | b"true"
            ),
            5 => matches!(word, b"while" | b"local" | b"false"),
            6 => matches!(word, b"export" | b"return"),
            8 => word == b"function",
            _ => false,
        },
        Lang::Python => match wlen {
            2 => matches!(word, b"if" | b"in" | b"as" | b"or" | b"is"),
            3 => matches!(word, b"def" | b"for" | b"try" | b"and" | b"not"),
            4 => matches!(
                word,
                b"elif" | b"else" | b"pass" | b"with" | b"from" | b"True" | b"None" | b"self"
            ),
            5 => matches!(
                word,
                b"class"
                    | b"while"
                    | b"break"
                    | b"raise"
                    | b"yield"
                    | b"async"
                    | b"await"
                    | b"False"
            ),
            6 => matches!(word, b"return" | b"except" | b"import" | b"lambda"),
            7 => word == b"finally",
            8 => word == b"continue",
            _ => false,
        },
        Lang::CStyle => match wlen {
            2 => matches!(word, b"if" | b"do"),
            3 => matches!(word, b"int" | b"for" | b"new" | b"var" | b"val" | b"fun"),
            4 => matches!(
                word,
                b"long"
                    | b"char"
                    | b"void"
                    | b"bool"
                    | b"auto"
                    | b"enum"
                    | b"else"
                    | b"case"
                    | b"true"
                    | b"func"
            ),
            5 => matches!(
                word,
                b"short"
                    | b"float"
                    | b"const"
                    | b"class"
                    | b"using"
                    | b"while"
                    | b"break"
                    | b"false"
                    | b"final"
            ),
            6 => matches!(
                word,
                b"double"
                    | b"static"
                    | b"struct"
                    | b"public"
                    | b"return"
                    | b"switch"
                    | b"delete"
                    | b"import"
            ),
            7 => matches!(
                word,
                b"private" | b"virtual" | b"default" | b"nullptr" | b"package"
            ),
            8 => matches!(word, b"template" | b"typename" | b"override" | b"continue"),
            9 => matches!(word, b"namespace" | b"protected"),
            _ => false,
        },
        Lang::YamlToml => match wlen {
            2 => word == b"no",
            3 => word == b"yes",
            4 => matches!(word, b"true" | b"null"),
            5 => word == b"false",
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reconstruct_html(code: &str, ranges: &[HighlightRange]) -> String {
        let mut out = String::with_capacity(code.len() + ranges.len() * 32);
        let mut cursor = 0usize;
        for r in ranges {
            assert!(r.start >= cursor, "overlapping or unsorted range: {r:?}");
            assert!(
                r.end > r.start && r.end <= code.len(),
                "invalid bounds: {r:?}"
            );
            push_escaped_text(&mut out, &code[cursor..r.start]);
            out.push_str("<span class=\"scribbly-hl-");
            out.push_str(r.kind);
            out.push_str("\">");
            push_escaped_text(&mut out, &code[r.start..r.end]);
            out.push_str("</span>");
            cursor = r.end;
        }
        push_escaped_text(&mut out, &code[cursor..]);
        out
    }

    #[test]
    fn highlight_ranges_exact_utf8_offsets_with_html_entities() {
        let rust = "let msg = \"café 🦀 & <tag> 'q' 日本語\"; // 日本語 & <ok> \"'\nif a < b && c > d { run(42); }";
        let ranges = highlight_ranges("rust", rust);
        assert!(ranges
            .iter()
            .any(|r| r.kind == "str" && &rust[r.start..r.end] == "\"café 🦀 & <tag> 'q' 日本語\""));
        assert!(ranges
            .iter()
            .any(|r| r.kind == "com" && &rust[r.start..r.end] == "// 日本語 & <ok> \"'"));
        assert!(ranges
            .iter()
            .any(|r| r.kind == "fn" && &rust[r.start..r.end] == "run"));
        assert!(ranges
            .iter()
            .any(|r| r.kind == "num" && &rust[r.start..r.end] == "42"));

        let mut direct_html = String::new();
        push_highlighted(&mut direct_html, "rust", rust);
        assert_eq!(reconstruct_html(rust, &ranges), direct_html);

        let html_src = "<!-- 日本語 & <x> -->\n<a href=\"https://a.test/?x=1&y=2\" data-q='café'>&lt;🦀&gt;</a>";
        let hr = highlight_ranges("html", html_src);
        assert!(hr
            .iter()
            .any(|r| r.kind == "com" && &html_src[r.start..r.end] == "<!-- 日本語 & <x> -->"));
        assert!(
            hr.iter()
                .any(|r| r.kind == "str"
                    && &html_src[r.start..r.end] == "\"https://a.test/?x=1&y=2\"")
        );
        assert!(hr
            .iter()
            .any(|r| r.kind == "str" && &html_src[r.start..r.end] == "'café'"));
        let mut h_out = String::new();
        push_highlighted(&mut h_out, "html", html_src);
        assert_eq!(reconstruct_html(html_src, &hr), h_out);
    }

    #[test]
    fn highlight_ranges_matches_html_for_all_11_language_families() {
        let samples: &[(&str, &str)] = &[
            ("php", "<?php // café\n$x = \"a & <b> 'c' 🦀\"; echo fn_call(10);"),
            ("rust", "pub fn demo(x: MyType) -> u32 { let c = 'é'; /* 🦀 */ 0x2a }"),
            ("js", "const s = `a < b & \"${x}\" 'y' 日本語`; run(3.14); // ok"),
            ("json", "{\"café & <k>\": \"🦀 'v' \\\"q\\\"\", \"n\": -12.5, \"ok\": true}"),
            ("sql", "SELECT name FROM users WHERE a <> 'O\\'Brien & café' -- 🦀\nLIMIT 5;"),
            ("bash", "export FOO=\"café & <bar> 'z' 🦀\" # comment\necho $FOO"),
            ("python", "def greet(x):\n    # 日本語 & <x>\n    return \"café 'ok'\" if x else None"),
            ("c", "int main() { MyStruct s; /* <a&b> 🦀 */ return foo(7); }"),
            ("html", "<!-- a&b --><div title=\"<'🦀'>\" data-x='é'>hi</div>"),
            ("css", "/* 🦀 & <c> */ @media screen { a::after { content: \"café '\"; color: #ff00aa; width: 12px; } }"),
            ("yaml", "title: \"café & <x> 'y' 🦀\" # 日本語\nenabled: true\nport: 8080"),
        ];
        for &(lang, code) in samples {
            let ranges = highlight_ranges(lang, code);
            assert!(!ranges.is_empty(), "expected tokens for lang={lang}");
            let mut html = String::new();
            push_highlighted(&mut html, lang, code);
            assert_eq!(
                reconstruct_html(code, &ranges),
                html,
                "range/html mismatch for lang={lang}"
            );
        }
        assert!(highlight_ranges("plain", "let x = 1;").is_empty());
        assert!(highlight_ranges("rust", "").is_empty());
    }
}
