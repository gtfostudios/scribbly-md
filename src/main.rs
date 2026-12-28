//! Zero-dependency CLI frontend for `scribbly-md`.
//!
//! Subcommands:
//!   scribbly-md render [FILE]      Render Markdown to HTML (default when omitted)
//!   scribbly-md plain [FILE]       Extract clean plain text for TTS/search
//!   scribbly-md toc [FILE]         Extract heading outline as JSON
//!   scribbly-md frontmatter [FILE] Extract YAML/TOML frontmatter as JSON
//!   scribbly-md normalize [FILE]   Repair noisy/OCR Markdown
//!   scribbly-md chunks [FILE]      Split into heading-aware RAG chunks as JSON

use std::env;
use std::fs;
use std::io::{self, BufWriter, Read, Write};
use std::process;

use scribbly_md::{
    chunk_markdown, extract_frontmatter, extract_plain_text, extract_toc, normalize_markdown,
    render_markdown_to_writer, OutputStyle, RenderOptions,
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
           plain         Extract clean plain text (strips code fences and markup)\n\
           toc           Extract heading outline as JSON\n\
           frontmatter   Extract YAML (---) or TOML (+++) frontmatter as JSON\n\
           normalize     Repair OCR/LLM Markdown (tables, headings, fences, BOM)\n\
           chunks        Split into heading-aware semantic RAG chunks as JSON\n\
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
         CHUNKS OPTIONS:\n\
           --max-chars <N>             Target max characters per chunk (default: 1200)\n\
         \n\
         GENERAL:\n\
           -o, --output <FILE>         Write output to file instead of stdout\n\
           -h, --help                  Print this help message\n\
           -V, --version               Print version"
    );
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() && io::IsTerminal::is_terminal(&io::stdin()) {
        print_help();
        return;
    }

    let mut cmd = "render";
    let mut idx = 0usize;
    if let Some(first) = args.first().map(String::as_str) {
        match first {
            "render" | "plain" | "toc" | "frontmatter" | "normalize" | "chunks" => {
                cmd = first;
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
    let mut max_chars: usize = 1200;
    let mut input_path: Option<String> = None;
    let mut output_path: Option<String> = None;

    while idx < args.len() {
        match args[idx].as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("scribbly-md {VERSION}");
                return;
            }
            "--style" => {
                idx += 1;
                let val = args.get(idx).map(String::as_str).unwrap_or("");
                opts.output_style = match val {
                    "semantic" => OutputStyle::Semantic,
                    "utility" => OutputStyle::Utility,
                    other => {
                        eprintln!(
                            "scribbly-md: invalid --style '{other}' (expected semantic or utility)"
                        );
                        process::exit(2);
                    }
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
                max_chars = args
                    .get(idx)
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&n| n >= 200)
                    .unwrap_or_else(|| {
                        eprintln!("scribbly-md: --max-chars expects an integer >= 200");
                        process::exit(2);
                    });
            }
            "-o" | "--output" => {
                idx += 1;
                output_path = args.get(idx).cloned();
            }
            "-" => input_path = None,
            flag if flag.starts_with('-') => {
                eprintln!("scribbly-md: unknown flag '{flag}' (try --help)");
                process::exit(2);
            }
            file => {
                input_path = Some(file.to_string());
            }
        }
        idx += 1;
    }

    let input = match input_path {
        Some(ref path) => fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("scribbly-md: failed to read '{path}': {e}");
            process::exit(1);
        }),
        None => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                eprintln!("scribbly-md: failed to read stdin: {e}");
                process::exit(1);
            }
            buf
        }
    };

    if cmd == "render" {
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
                eprintln!("scribbly-md: write error: {e}");
                process::exit(1);
            }
        }
        return;
    }

    let output = match cmd {
        "plain" => extract_plain_text(&input),
        "toc" => serde_json::to_string(&extract_toc(&input)).unwrap_or_else(|_| "[]".to_string()),
        "frontmatter" => serde_json::to_string(&extract_frontmatter(&input))
            .unwrap_or_else(|_| "null".to_string()),
        "normalize" => normalize_markdown(&input),
        "chunks" => serde_json::to_string(&chunk_markdown(&input, max_chars))
            .unwrap_or_else(|_| "[]".to_string()),
        _ => unreachable!(),
    };

    if let Some(ref out_file) = output_path {
        if let Err(e) = fs::write(out_file, output.as_bytes()) {
            eprintln!("scribbly-md: failed to write '{out_file}': {e}");
            process::exit(1);
        }
    } else {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        if let Err(e) = handle.write_all(output.as_bytes()) {
            if e.kind() != io::ErrorKind::BrokenPipe {
                eprintln!("scribbly-md: write error: {e}");
                process::exit(1);
            }
        }
    }
}
