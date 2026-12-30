//! Zero-dependency CLI frontend for `scribbly-md`.
//!
//! Subcommands:
//!   scribbly-md render [FILE]      Render Markdown to HTML (default when omitted)
//!   scribbly-md inspect [FILE]     Inspect document stats, frontmatter, headings, and links
//!   scribbly-md plain [FILE]       Extract clean plain text for TTS/search
//!   scribbly-md toc [FILE]         Extract heading outline as JSON (or TSV with --ai)
//!   scribbly-md frontmatter [FILE] Extract YAML/TOML frontmatter as JSON (or TSV with --ai)
//!   scribbly-md normalize [FILE]   Repair noisy/OCR Markdown
//!   scribbly-md chunks [FILE]      Split into heading-aware RAG chunks as JSON (or TSV with --ai)

#![forbid(unsafe_code)]

mod cli_ai;

use std::env;
use std::fs;
use std::io::{self, BufWriter, Read, Write};
use std::process;

use scribbly_md::{
    chunk_markdown, extract_frontmatter, extract_plain_text, extract_toc, normalize_markdown,
    render_markdown, render_markdown_to_writer, OutputStyle, RenderOptions,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!(
        "scribbly-md {VERSION} - SIMD Rust CommonMark + GFM Markdown engine\n\
         \n\
         USAGE:\n\
           scribbly-md [COMMAND] [OPTIONS] [FILE]\n\
         \n\
         COMMANDS:\n\
           render        Render Markdown to safe HTML (default)\n\
           inspect       Inspect document stats, frontmatter, headings, and links\n\
           plain         Extract clean plain text (strips code fences and markup)\n\
           toc           Extract heading outline as JSON (or TSV with --ai)\n\
           frontmatter   Extract YAML (---) or TOML (+++) frontmatter as JSON (or TSV with --ai)\n\
           normalize     Repair OCR/LLM Markdown (tables, headings, fences, BOM)\n\
           chunks        Split into heading-aware semantic RAG chunks as JSON (or TSV with --ai)\n\
         \n\
         AGENT / INSPECTION OPTIONS:\n\
           --ai                        Emit compact agent-readable @header + TSV output\n\
           --top <N>                   Max rows per section in --ai mode (default: 25, 0 = all)\n\
           --json                      Emit JSON output (for inspect, toc, frontmatter, chunks)\n\
         \n\
         RENDER OPTIONS:\n\
           --style <semantic|utility>  HTML output style (default: semantic)\n\
           --no-highlight              Disable zero-JS syntax highlighting\n\
           --soft-breaks               Convert single newlines to <br>\n\
           --no-heading-ids            Omit id=\"slug\" anchors on headings\n\
           --embeds                    Enable standalone YouTube/X embeds\n\
           --no-embeds                 Disable standalone YouTube/X embeds (default)\n\
           --no-autolink               Disable bare URL autolinking\n\
           --no-spoilers               Disable ||spoiler|| inline spans\n\
           --no-emoji                  Disable :shortcode: emoji replacement\n\
           --local-images              Allow safe root-relative local images\n\
           --external-images           Allow safe external http(s):// images\n\
           --smart                     Enable smart typographic punctuation\n\
           --math                      Enable $inline$ and $$display$$ math\n\
           --definition-lists          Enable <dl>/<dt>/<dd> definition lists\n\
           --sub-sup                   Enable ~sub~ and ^sup^ syntax\n\
           --wikilinks                 Enable [[Page]] and [[Page|Label]] links\n\
         \n\
         CHUNKS / PLAIN OPTIONS:\n\
           --max-chars <N>             Target max chars per chunk (default: 1200) or plain --ai preview (default: 512)\n\
         \n\
         GENERAL:\n\
           -o, --output <FILE>         Write output to file instead of stdout\n\
           -h, --help                  Print this help message\n\
           -V, --version               Print version"
    );
}

fn die(ai_mode: bool, code: i32, cause: &str, hint: Option<&str>) -> ! {
    if ai_mode {
        eprintln!("{}", cli_ai::format_ai_error(cause, hint));
    } else {
        eprintln!("scribbly-md: {cause}");
    }
    process::exit(code);
}

fn parse_usize_flag(flag: &str, raw: Option<&str>, ai_mode: bool) -> usize {
    raw.and_then(|s| s.parse::<usize>().ok())
        .unwrap_or_else(|| {
            die(
                ai_mode,
                2,
                &format!("{flag} expects a non-negative integer"),
                Some(&format!("pass {flag} 25 or {flag} 0 for all")),
            );
        })
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() && io::IsTerminal::is_terminal(&io::stdin()) {
        print_help();
        return;
    }

    // Pre-scan for --ai so CLI parse errors also follow the !err scribbly-md: contract.
    let mut ai_mode = args.iter().any(|a| a == "--ai");

    let mut cmd = "render";
    let mut explicit_cmd = false;
    let mut idx = 0usize;
    if let Some(first) = args.first().map(String::as_str) {
        match first {
            "render" | "inspect" | "plain" | "toc" | "frontmatter" | "normalize" | "chunks" => {
                cmd = first;
                explicit_cmd = true;
                idx = 1;
            }
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("scribbly-md {VERSION}");
                return;
            }
            _ => {}
        }
    }

    let mut opts = RenderOptions {
        output_style: OutputStyle::Semantic,
        soft_breaks: false,
        ..Default::default()
    };
    let mut json_mode = false;
    let mut ai_top: usize = cli_ai::DEFAULT_AI_TOP;
    let mut max_chars_opt: Option<usize> = None;
    let mut input_path: Option<String> = None;
    let mut output_path: Option<String> = None;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if let Some(val) = arg.strip_prefix("--top=") {
            ai_top = parse_usize_flag("--top", Some(val), ai_mode);
            idx += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--max-chars=") {
            max_chars_opt = Some(parse_usize_flag("--max-chars", Some(val), ai_mode));
            idx += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--style=") {
            opts.output_style = match val {
                "semantic" => OutputStyle::Semantic,
                "utility" => OutputStyle::Utility,
                other => die(
                    ai_mode,
                    2,
                    &format!("invalid --style '{other}' (expected semantic or utility)"),
                    Some("use --style semantic or --style utility"),
                ),
            };
            idx += 1;
            continue;
        }

        match arg {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("scribbly-md {VERSION}");
                return;
            }
            "--ai" => ai_mode = true,
            "--json" => json_mode = true,
            "--top" => {
                idx += 1;
                ai_top = parse_usize_flag("--top", args.get(idx).map(String::as_str), ai_mode);
            }
            "--style" => {
                idx += 1;
                let val = args.get(idx).map(String::as_str).unwrap_or("");
                opts.output_style = match val {
                    "semantic" => OutputStyle::Semantic,
                    "utility" => OutputStyle::Utility,
                    other => die(
                        ai_mode,
                        2,
                        &format!("invalid --style '{other}' (expected semantic or utility)"),
                        Some("use --style semantic or --style utility"),
                    ),
                };
            }
            "--no-highlight" => opts.syntax_highlight = false,
            "--soft-breaks" => opts.soft_breaks = true,
            "--no-heading-ids" => opts.heading_ids = false,
            "--embeds" => opts.auto_embeds = true,
            "--no-embeds" => opts.auto_embeds = false,
            "--no-autolink" => opts.autolink_urls = false,
            "--no-spoilers" => opts.spoilers = false,
            "--no-emoji" => opts.emoji_shortcodes = false,
            "--local-images" => opts.allow_local_images = true,
            "--external-images" => opts.allow_external_images = true,
            "--smart" => opts.smart_punctuation = true,
            "--math" => opts.math = true,
            "--definition-lists" => opts.definition_lists = true,
            "--sub-sup" => opts.sub_sup = true,
            "--wikilinks" => opts.wikilinks = true,
            "--max-chars" => {
                idx += 1;
                max_chars_opt = Some(parse_usize_flag(
                    "--max-chars",
                    args.get(idx).map(String::as_str),
                    ai_mode,
                ));
            }
            "-o" | "--output" => {
                idx += 1;
                output_path = args.get(idx).cloned();
            }
            "-" => input_path = None,
            flag if flag.starts_with('-') => die(
                ai_mode,
                2,
                &format!("unknown flag '{flag}' (try --help)"),
                Some("run scribbly-md --help"),
            ),
            file => {
                input_path = Some(file.to_string());
            }
        }
        idx += 1;
    }

    // Validate chunk max-chars floor only for `chunks` so `plain --ai --max-chars 0` works cleanly.
    let chunk_max_chars = match (cmd, max_chars_opt) {
        ("chunks", Some(n)) if n >= 200 => n,
        ("chunks", Some(_)) => die(
            ai_mode,
            2,
            "--max-chars expects an integer >= 200",
            Some("use --max-chars 1200"),
        ),
        _ => max_chars_opt.unwrap_or(1200),
    };

    let source_label = input_path.as_deref().unwrap_or("stdin");
    let input = match input_path {
        Some(ref path) => fs::read_to_string(path).unwrap_or_else(|e| {
            die(ai_mode, 1, &format!("failed to read '{path}': {e}"), None);
        }),
        None => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                die(ai_mode, 1, &format!("failed to read stdin: {e}"), None);
            }
            buf
        }
    };

    // Preserve default Markdown -> HTML streaming output 100% untouched when --ai is NOT set.
    if cmd == "render" && !ai_mode {
        let res = match output_path {
            Some(ref out_file) => fs::File::create(out_file).and_then(|f| {
                let mut w = BufWriter::with_capacity(65_536, f);
                render_markdown_to_writer(&input, &opts, &mut w)?;
                w.flush()
            }),
            None => {
                let stdout = io::stdout();
                let mut w = BufWriter::with_capacity(65_536, stdout.lock());
                render_markdown_to_writer(&input, &opts, &mut w).and_then(|()| w.flush())
            }
        };
        if let Err(e) = res {
            if e.kind() != io::ErrorKind::BrokenPipe {
                die(ai_mode, 1, &format!("write error: {e}"), None);
            }
        }
        return;
    }

    let output = match (cmd, ai_mode) {
        ("render", true) => {
            let doc = cli_ai::inspect_markdown(&input);
            let html_bytes = if explicit_cmd {
                Some(render_markdown(&input, &opts).len())
            } else {
                None
            };
            cli_ai::format_inspect_ai(&doc, source_label, ai_top, html_bytes)
        }
        ("inspect", true) => {
            let doc = cli_ai::inspect_markdown(&input);
            cli_ai::format_inspect_ai(&doc, source_label, ai_top, None)
        }
        ("inspect", false) => {
            let doc = cli_ai::inspect_markdown(&input);
            if json_mode {
                serde_json::to_string(&doc).unwrap_or_else(|_| "{}".to_string())
            } else {
                cli_ai::format_inspect_human(&doc, source_label)
            }
        }
        ("plain", true) => {
            let plain = extract_plain_text(&input);
            let preview_cap = max_chars_opt.unwrap_or(cli_ai::DEFAULT_PLAIN_PREVIEW_CHARS);
            cli_ai::format_plain_ai(&input, &plain, source_label, preview_cap)
        }
        ("plain", false) => extract_plain_text(&input),
        ("toc", true) => {
            let toc = extract_toc(&input);
            cli_ai::format_toc_ai(&input, &toc, source_label, ai_top)
        }
        ("toc", false) => {
            serde_json::to_string(&extract_toc(&input)).unwrap_or_else(|_| "[]".to_string())
        }
        ("frontmatter", true) => {
            let fm = extract_frontmatter(&input);
            cli_ai::format_frontmatter_ai(&input, fm.as_ref(), source_label, ai_top)
        }
        ("frontmatter", false) => serde_json::to_string(&extract_frontmatter(&input))
            .unwrap_or_else(|_| "null".to_string()),
        ("normalize", true) => {
            let normalized = normalize_markdown(&input);
            cli_ai::format_normalize_ai(&input, &normalized, source_label)
        }
        ("normalize", false) => normalize_markdown(&input),
        ("chunks", true) => {
            let chunks = chunk_markdown(&input, chunk_max_chars);
            cli_ai::format_chunks_ai(&input, &chunks, chunk_max_chars, source_label, ai_top)
        }
        ("chunks", false) => serde_json::to_string(&chunk_markdown(&input, chunk_max_chars))
            .unwrap_or_else(|_| "[]".to_string()),
        _ => unreachable!(),
    };

    if let Some(ref out_file) = output_path {
        if let Err(e) = fs::write(out_file, output.as_bytes()) {
            die(
                ai_mode,
                1,
                &format!("failed to write '{out_file}': {e}"),
                None,
            );
        }
    } else {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        if let Err(e) = handle.write_all(output.as_bytes()) {
            if e.kind() != io::ErrorKind::BrokenPipe {
                die(ai_mode, 1, &format!("write error: {e}"), None);
            }
        }
    }
}
