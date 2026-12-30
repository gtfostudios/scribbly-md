use std::io::Write;
use std::process::{Command, Stdio};

fn scribbly_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scribbly-md"))
}

fn run_with_stdin(args: &[&str], input: &str) -> std::process::Output {
    let mut child = scribbly_cmd()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn scribbly-md");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait scribbly-md")
}

#[test]
fn default_render_html_stream_is_untouched() {
    let out = run_with_stdin(&[], "# Hello\n\nWorld\n");
    assert_eq!(out.status.code(), Some(0));
    let html = String::from_utf8(out.stdout).unwrap();
    assert!(html.contains("<h1 id=\"hello\">Hello</h1>"));
    assert!(html.contains("<p>World</p>"));
    assert!(!html.contains("@scribbly-md"));
}

#[test]
fn ai_inspect_and_subcommands_emit_valid_tsv_and_preserve_json() {
    let doc = "---\ntitle: Agent Guide\nauthor: GTFO\n---\n\n\
               # Intro\n\nSee [Rust](https://www.rust-lang.org) and [Docs](https://docs.rs).\n\n\
               ## Details\n\nBody text with details.\n\n\
               ### Deep Dive\n\nMore text here.\n";

    // Default `scribbly-md --ai` emits full inspect summary
    let out = run_with_stdin(&["--ai", "--top", "1"], doc);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("@scribbly-md bytes="));
    assert!(stdout.contains("#frontmatter[1/2]\tkey\tvalue\n"));
    assert!(stdout.contains("#headings[1/3]\tlevel\tid\ttext\n"));
    assert!(stdout.contains("#links[1/2]\ttext\turl\n"));
    assert!(stdout.contains("> omitted=2 next=\"scribbly-md toc --ai --top 3\""));

    // `toc` without --ai stays valid JSON; with --ai emits TSV
    let toc_json = run_with_stdin(&["toc"], doc);
    assert_eq!(toc_json.status.code(), Some(0));
    let parsed: serde_json::Value = serde_json::from_slice(&toc_json.stdout).unwrap();
    assert_eq!(parsed.as_array().unwrap().len(), 3);

    let toc_ai = run_with_stdin(&["toc", "--ai", "--top=0"], doc);
    assert_eq!(toc_ai.status.code(), Some(0));
    let toc_str = String::from_utf8(toc_ai.stdout).unwrap();
    assert!(toc_str.starts_with("@scribbly-md cmd=toc "));
    assert!(toc_str.contains("#headings[3/3]\tlevel\tid\ttext\n"));
    assert!(!toc_str.contains("> omitted="));

    // `frontmatter` without --ai stays valid JSON; with --ai emits TSV
    let fm_json = run_with_stdin(&["frontmatter"], doc);
    assert_eq!(fm_json.status.code(), Some(0));
    let fm_val: serde_json::Value = serde_json::from_slice(&fm_json.stdout).unwrap();
    assert_eq!(fm_val["format"], "yaml");

    let fm_ai = run_with_stdin(&["frontmatter", "--ai"], doc);
    assert_eq!(fm_ai.status.code(), Some(0));
    let fm_str = String::from_utf8(fm_ai.stdout).unwrap();
    assert!(fm_str.contains("present=true format=yaml"));
    assert!(fm_str.contains("title\tAgent Guide\n"));

    // `chunks` without --ai stays valid JSON; with --ai emits TSV
    let chunks_json = run_with_stdin(&["chunks"], doc);
    assert_eq!(chunks_json.status.code(), Some(0));
    let chunks_val: serde_json::Value = serde_json::from_slice(&chunks_json.stdout).unwrap();
    assert!(!chunks_val.as_array().unwrap().is_empty());

    let chunks_ai = run_with_stdin(&["chunks", "--ai", "--top", "1"], doc);
    assert_eq!(chunks_ai.status.code(), Some(0));
    let chunks_str = String::from_utf8(chunks_ai.stdout).unwrap();
    assert!(chunks_str.starts_with("@scribbly-md cmd=chunks "));
    assert!(chunks_str.contains("#chunks[1/"));

    // `plain --ai` and `normalize --ai`
    let plain_ai = run_with_stdin(&["plain", "--ai", "--max-chars", "24"], doc);
    assert_eq!(plain_ai.status.code(), Some(0));
    let plain_str = String::from_utf8(plain_ai.stdout).unwrap();
    assert!(plain_str.starts_with("@scribbly-md cmd=plain "));
    assert!(plain_str.contains("#plain[24/"));

    let norm_ai = run_with_stdin(&["normalize", "--ai"], "##NoSpace\r\n");
    assert_eq!(norm_ai.status.code(), Some(0));
    let norm_str = String::from_utf8(norm_ai.stdout).unwrap();
    assert!(norm_str.contains("cmd=normalize "));
    assert!(norm_str.contains("changed=true"));
}

#[test]
fn ai_errors_emit_single_line_err_prefix_on_stderr() {
    let out = scribbly_cmd()
        .args(["inspect", "--ai", "/nonexistent/path/scribbly_missing.md"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with("!err scribbly-md: "));
    assert_eq!(stderr.lines().count(), 1);

    let bad_flag = scribbly_cmd()
        .args(["toc", "--ai", "--bogus-flag"])
        .output()
        .unwrap();
    assert_eq!(bad_flag.status.code(), Some(2));
    let bad_err = String::from_utf8(bad_flag.stderr).unwrap();
    assert!(bad_err.starts_with("!err scribbly-md: "));
    assert_eq!(bad_err.lines().count(), 1);
}
