#!/usr/bin/env php
<?php

declare(strict_types=1);

require_once dirname(__DIR__) . '/src/Markdown.php';

use Scribbly\Md\Markdown;

function assertTrue(bool $cond, string $msg): void
{
    if (!$cond) {
        fwrite(STDERR, "[FAIL] {$msg}\n");
        exit(1);
    }
    echo "[PASS] {$msg}\n";
}

assertTrue(Markdown::isAvailable(), 'scribbly-md FFI loaded (' . (Markdown::resolvedLibraryPath() ?? 'none') . ')');
assertTrue(Markdown::abiVersion() === Markdown::ABI_VERSION, 'ABI version === 4');

$md = "# Guide\n\n> [!TIP]\n> Fast **Rust** Markdown :fire:\n\n## Code\n\n```rust\nfn main() { println!(\"ok\"); }\n```\n";
$html = Markdown::render($md);
assertTrue(is_string($html) && str_contains($html, 'id="guide"') && str_contains($html, 'ui-prose-callout-tip') && str_contains($html, 'scribbly-hl-kw'), 'render() emitted anchors, callout, and syntax highlight tokens');

$plain = Markdown::plainText($md);
assertTrue(is_string($plain) && str_contains($plain, 'Fast Rust Markdown') && !str_contains($plain, 'println!'), 'plainText() stripped code blocks and markup');

$toc = Markdown::toc($md);
assertTrue(is_array($toc) && count($toc) === 2 && $toc[0]['id'] === 'guide' && $toc[1]['id'] === 'code', 'toc() extracted deterministic heading anchors');

$norm = Markdown::normalize("##NoSpace\r\n\r\n```rust\nlet x = 1;");
assertTrue(is_string($norm) && str_starts_with($norm, "## NoSpace\n\n") && str_ends_with($norm, "\n```"), 'normalize() fixed heading spacing, CRLF, and unclosed fence');

$chunks = Markdown::chunks($md, 500);
assertTrue(is_array($chunks) && count($chunks) >= 2, 'chunks() produced heading-aware RAG chunks (' . count((array)$chunks) . ')');

$fmDoc = "---\ntitle: Guide\n---\n\n# Semantic\n\nSee [Intro](#intro) and \$x^2\$.\n";
$fm = Markdown::frontmatter($fmDoc);
assertTrue(is_array($fm) && $fm['format'] === 'yaml' && str_contains($fm['raw'], 'title: Guide'), 'frontmatter() extracted YAML metadata block');

$semHtml = Markdown::render($fmDoc, ['output_style' => 'semantic', 'math' => true, 'soft_breaks' => false]);
assertTrue(is_string($semHtml) && !str_contains($semHtml, 'title: Guide') && str_contains($semHtml, '<h1 id="semantic">Semantic</h1>') && str_contains($semHtml, 'math-inline'), 'render() semantic mode stripped frontmatter and rendered math + anchor');

$ranges = Markdown::highlightRanges('rust', 'pub fn add() -> u32 { 42 }');
assertTrue(is_array($ranges) && count($ranges) >= 3 && $ranges[0]['kind'] === 'kw', 'highlightRanges() returned token byte offsets (' . count((array)$ranges) . ')');

echo "\nAll scribbly-md PHP FFI smoke tests passed!\n";
