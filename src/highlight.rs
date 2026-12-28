//! Zero-JS, zero-regex server-side syntax highlighter for fenced code blocks.
//! Emits theme-safe `.scribbly-hl-*` semantic token spans (defined in `css/scribbly-hl.css`)
//! so code blocks stay WCAG-AA compliant across dark and light themes.

use serde::Serialize;

use crate::escape::push_escaped_text;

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
    fn push_token(&mut self, kind: &'static str, start: usize, end: usize);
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
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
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
            sink.push_token("num", start, i);
            plain_start = i;
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < len && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word = &code[start..i];
            if matches!(word, "true" | "false" | "null") {
                if start > plain_start {
                    sink.push_plain(plain_start, start);
                }
                sink.push_token("kw", start, i);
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
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < len {
        // HTML comment: <!-- ... -->
        if bytes[i] == b'<' && code[i..].starts_with("<!--") {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            if let Some(rel) = code[i + 4..].find("-->") {
                i = i + 4 + rel + 3;
            } else {
                i = len;
            }
            sink.push_token("com", start, i);
            plain_start = i;
            continue;
        }

        // Tag: <tag attr="val">
        if bytes[i] == b'<'
            && i + 1 < len
            && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'/' || bytes[i + 1] == b'!')
        {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            // Emit `<` or `</`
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
                sink.push_token("kw", tag_start, j);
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
                    j += 1;
                    while j < len && bytes[j] != q {
                        j += 1;
                    }
                    if j < len {
                        j += 1;
                    }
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
                    sink.push_token("attr", a_start, j);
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
            continue;
        }
        i += 1;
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
            if let Some(rel) = code[i + 2..].find("*/") {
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
            sink.push_token("kw", start, i);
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
            sink.push_token("num", start, i);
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
                sink.push_token("num", start, i);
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

        // 1. Line comments (`//`, `#`, `-- `)
        if supports_slash_com && b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            sink.push_token("com", start, i);
            plain_start = i;
            continue;
        }
        if supports_slash_com && b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            if let Some(rel) = code[i + 2..].find("*/") {
                i = i + 2 + rel + 2;
            } else {
                i = len;
            }
            sink.push_token("com", start, i);
            plain_start = i;
            continue;
        }
        if supports_hash_com && b == b'#' {
            // In Rust/C, `#` is macro/attribute/preprocessor, not a comment; here only PHP/Bash/Python/YAML
            if !(lang == Lang::Php && i + 1 < len && bytes[i + 1] == b'[') {
                if i > plain_start {
                    sink.push_plain(plain_start, i);
                }
                let start = i;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                sink.push_token("com", start, i);
                plain_start = i;
                continue;
            }
        }
        if supports_dash_com && b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            sink.push_token("com", start, i);
            plain_start = i;
            continue;
        }

        // 2. String literals (`"..."`, `'...'`, or backticks)
        if b == b'"' || (b == b'\'' && lang != Lang::Rust) || (supports_backtick_str && b == b'`') {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            i = scan_quoted(bytes, i, b);
            sink.push_token("str", start, i);
            plain_start = i;
            continue;
        }
        // Rust char literal `'a'` / `'\n'` (don't confuse with lifetime `'a`)
        if lang == Lang::Rust && b == b'\'' && i + 2 < len {
            let next = bytes[i + 1];
            if next == b'\\' && i + 3 < len && bytes[i + 3] == b'\'' {
                if i > plain_start {
                    sink.push_plain(plain_start, i);
                }
                sink.push_token("str", i, i + 4);
                i += 4;
                plain_start = i;
                continue;
            } else if next != b'\'' && bytes[i + 2] == b'\'' {
                if i > plain_start {
                    sink.push_plain(plain_start, i);
                }
                sink.push_token("str", i, i + 3);
                i += 3;
                plain_start = i;
                continue;
            }
        }

        // 3. PHP / Bash `$variable`
        if matches!(lang, Lang::Php | Lang::Bash)
            && b == b'$'
            && i + 1 < len
            && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_')
        {
            if i > plain_start {
                sink.push_plain(plain_start, i);
            }
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            sink.push_token("attr", start, i);
            plain_start = i;
            continue;
        }

        // 4. Numeric literals
        if b.is_ascii_digit() {
            let prev_ok = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if prev_ok {
                if i > plain_start {
                    sink.push_plain(plain_start, i);
                }
                let start = i;
                if b == b'0' && i + 1 < len && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B') {
                    i += 2;
                    while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                        i += 1;
                    }
                } else {
                    while i < len && (bytes[i].is_ascii_digit() || matches!(bytes[i], b'.' | b'_'))
                    {
                        i += 1;
                    }
                }
                sink.push_token("num", start, i);
                plain_start = i;
                continue;
            }
        }

        // 5. Identifiers -> keyword, function call, or PascalCase type
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &code[start..i];
            let kind = if is_keyword(lang, word) {
                Some("kw")
            } else if i < len && bytes[i] == b'(' {
                Some("fn")
            } else if word.len() >= 2
                && bytes[start].is_ascii_uppercase()
                && word.bytes().any(|c| c.is_ascii_lowercase())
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
                sink.push_token(k, start, i);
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

#[inline]
fn scan_quoted(bytes: &[u8], start: usize, quote: u8) -> usize {
    let len = bytes.len();
    let mut i = start + 1;
    while i < len {
        if bytes[i] == b'\\' && i + 1 < len {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        if bytes[i] == b'\n' && quote != b'`' {
            return i;
        }
        i += 1;
    }
    len
}

fn is_keyword(lang: Lang, word: &str) -> bool {
    match lang {
        Lang::Php => matches!(
            word,
            "<?php"
                | "declare"
                | "strict_types"
                | "namespace"
                | "use"
                | "class"
                | "interface"
                | "trait"
                | "enum"
                | "extends"
                | "implements"
                | "public"
                | "protected"
                | "private"
                | "static"
                | "final"
                | "readonly"
                | "abstract"
                | "function"
                | "fn"
                | "const"
                | "return"
                | "if"
                | "else"
                | "elseif"
                | "match"
                | "switch"
                | "case"
                | "default"
                | "for"
                | "foreach"
                | "as"
                | "while"
                | "do"
                | "break"
                | "continue"
                | "try"
                | "catch"
                | "finally"
                | "throw"
                | "new"
                | "echo"
                | "true"
                | "false"
                | "null"
                | "array"
                | "string"
                | "int"
                | "float"
                | "bool"
                | "void"
                | "mixed"
                | "self"
                | "parent"
        ),
        Lang::Rust => matches!(
            word,
            "pub"
                | "fn"
                | "let"
                | "mut"
                | "const"
                | "static"
                | "struct"
                | "enum"
                | "trait"
                | "impl"
                | "for"
                | "in"
                | "while"
                | "loop"
                | "if"
                | "else"
                | "match"
                | "return"
                | "break"
                | "continue"
                | "use"
                | "mod"
                | "crate"
                | "self"
                | "Self"
                | "super"
                | "where"
                | "type"
                | "as"
                | "ref"
                | "move"
                | "async"
                | "await"
                | "unsafe"
                | "extern"
                | "true"
                | "false"
                | "Some"
                | "None"
                | "Ok"
                | "Err"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "usize"
                | "i32"
                | "i64"
                | "f32"
                | "f64"
                | "bool"
                | "str"
        ),
        Lang::Js => matches!(
            word,
            "const"
                | "let"
                | "var"
                | "function"
                | "return"
                | "if"
                | "else"
                | "switch"
                | "case"
                | "default"
                | "for"
                | "of"
                | "in"
                | "while"
                | "do"
                | "break"
                | "continue"
                | "try"
                | "catch"
                | "finally"
                | "throw"
                | "new"
                | "class"
                | "extends"
                | "import"
                | "export"
                | "from"
                | "async"
                | "await"
                | "typeof"
                | "instanceof"
                | "void"
                | "true"
                | "false"
                | "null"
                | "undefined"
                | "this"
                | "interface"
                | "type"
        ),
        Lang::Sql => {
            let mut buf = [0u8; 16];
            if word.len() > 16 {
                return false;
            }
            for (i, &b) in word.as_bytes().iter().enumerate() {
                buf[i] = b.to_ascii_uppercase();
            }
            let up = std::str::from_utf8(&buf[..word.len()]).unwrap_or("");
            matches!(
                up,
                "SELECT"
                    | "FROM"
                    | "WHERE"
                    | "INSERT"
                    | "INTO"
                    | "VALUES"
                    | "UPDATE"
                    | "SET"
                    | "DELETE"
                    | "CREATE"
                    | "ALTER"
                    | "DROP"
                    | "TABLE"
                    | "INDEX"
                    | "JOIN"
                    | "LEFT"
                    | "RIGHT"
                    | "INNER"
                    | "OUTER"
                    | "ON"
                    | "AS"
                    | "AND"
                    | "OR"
                    | "NOT"
                    | "NULL"
                    | "IS"
                    | "IN"
                    | "ORDER"
                    | "GROUP"
                    | "BY"
                    | "HAVING"
                    | "LIMIT"
                    | "OFFSET"
                    | "ASC"
                    | "DESC"
                    | "DISTINCT"
                    | "UNION"
                    | "CASE"
                    | "WHEN"
                    | "THEN"
                    | "ELSE"
                    | "END"
                    | "RETURNING"
                    | "PRIMARY"
                    | "KEY"
                    | "DEFAULT"
                    | "INT"
                    | "BIGINT"
                    | "VARCHAR"
                    | "TEXT"
                    | "TINYINT"
                    | "DATETIME"
                    | "TIMESTAMP"
                    | "TRUE"
                    | "FALSE"
            )
        }
        Lang::Bash => matches!(
            word,
            "if" | "then"
                | "else"
                | "elif"
                | "fi"
                | "for"
                | "in"
                | "do"
                | "done"
                | "while"
                | "case"
                | "esac"
                | "function"
                | "local"
                | "export"
                | "return"
                | "exit"
                | "set"
                | "echo"
                | "sudo"
                | "true"
                | "false"
        ),
        Lang::Python => matches!(
            word,
            "def"
                | "class"
                | "return"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "in"
                | "while"
                | "break"
                | "continue"
                | "pass"
                | "try"
                | "except"
                | "finally"
                | "raise"
                | "with"
                | "as"
                | "import"
                | "from"
                | "lambda"
                | "yield"
                | "async"
                | "await"
                | "and"
                | "or"
                | "not"
                | "is"
                | "True"
                | "False"
                | "None"
                | "self"
        ),
        Lang::CStyle => matches!(
            word,
            "int"
                | "long"
                | "short"
                | "char"
                | "float"
                | "double"
                | "void"
                | "bool"
                | "auto"
                | "const"
                | "static"
                | "struct"
                | "class"
                | "enum"
                | "namespace"
                | "using"
                | "template"
                | "typename"
                | "public"
                | "private"
                | "protected"
                | "virtual"
                | "override"
                | "return"
                | "if"
                | "else"
                | "switch"
                | "case"
                | "default"
                | "for"
                | "while"
                | "do"
                | "break"
                | "continue"
                | "new"
                | "delete"
                | "nullptr"
                | "true"
                | "false"
                | "func"
                | "package"
                | "import"
                | "var"
                | "val"
                | "fun"
                | "final"
        ),
        Lang::YamlToml => matches!(word, "true" | "false" | "null" | "yes" | "no"),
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
