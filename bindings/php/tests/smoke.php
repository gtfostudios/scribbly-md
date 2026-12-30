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
assertTrue(Markdown::abiVersion() === Markdown::ABI_VERSION && Markdown::ABI_VERSION === 5, 'ABI version === 5');

$md = "# Guide\n\n> [!TIP]\n> Fast **Rust** Markdown :fire: ||secret||\n\n> [!CAUTION]\n> Watch edges.\n\n## Code\n\n```rust\nfn main() { println!(\"ok\"); }\n```\n";
$semanticDefault = Markdown::render($md);
assertTrue(
    is_string($semanticDefault)
    && str_contains($semanticDefault, '<h1 id="guide">Guide</h1>')
    && str_contains($semanticDefault, 'markdown-alert-tip')
    && str_contains($semanticDefault, 'markdown-alert-caution')
    && str_contains($semanticDefault, 'class="scribbly-spoiler"')
    && str_contains($semanticDefault, 'scribbly-hl-kw')
    && !str_contains($semanticDefault, 'scribbly-callout-tip'),
    'render() defaults to semantic HTML5 with anchors, exact GFM alerts, spoiler, and syntax highlight tokens'
);

$utilityHtml = Markdown::render($md, ['output_style' => 'utility']);
assertTrue(
    is_string($utilityHtml)
    && str_contains($utilityHtml, 'scribbly-callout-tip')
    && str_contains($utilityHtml, 'scribbly-callout-caution')
    && str_contains($utilityHtml, 'class="scribbly-spoiler-btn"')
    && str_contains($utilityHtml, 'class="scribbly-code"')
    && str_contains($utilityHtml, 'scribbly-hl-kw')
    && !str_contains($utilityHtml, 'rounded-3xl')
    && !str_contains($utilityHtml, 'class="ui-'),
    'render() utility opt-in emitted self-contained scribbly-* callout, spoiler button, and code container'
);

$plainFeaturesOff = Markdown::render('||hidden|| :fire:', ['spoilers' => false, 'emoji_shortcodes' => false]);
assertTrue(
    is_string($plainFeaturesOff)
    && str_contains($plainFeaturesOff, '||hidden||')
    && str_contains($plainFeaturesOff, ':fire:')
    && !str_contains($plainFeaturesOff, 'scribbly-spoiler'),
    'render() disabled spoilers and emoji_shortcodes when set to false'
);

$imgHtml = Markdown::render('![Logo](/uploads/logo.png "Brand mark")', [
    'allow_local_images' => true,
    'local_image_prefixes' => ['/uploads/'],
]);
assertTrue(
    is_string($imgHtml)
    && str_contains($imgHtml, 'src="/uploads/logo.png"')
    && str_contains($imgHtml, 'title="Brand mark"'),
    'render() allowed local image matching prefix and preserved img title'
);

$blockedImg = Markdown::render('![Secret](/private/secret.png "No")', [
    'allow_local_images' => true,
    'local_image_prefixes' => ['/uploads/'],
]);
assertTrue(
    is_string($blockedImg) && !str_contains($blockedImg, '<img '),
    'render() blocked local image outside local_image_prefixes'
);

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

$mathHtml = Markdown::render($fmDoc, ['math' => true]);
assertTrue(is_string($mathHtml) && !str_contains($mathHtml, 'title: Guide') && str_contains($mathHtml, '<h1 id="semantic">Semantic</h1>') && str_contains($mathHtml, 'math-inline'), 'render() stripped frontmatter and rendered math + anchor');

$ranges = Markdown::highlightRanges('rust', 'pub fn add() -> u32 { 42 }');
assertTrue(is_array($ranges) && count($ranges) >= 3 && $ranges[0]['kind'] === 'kw', 'highlightRanges() returned token byte offsets (' . count((array)$ranges) . ')');

$customHtml = Markdown::render("# Custom\n\n[Link](https://example.com) and `code`", [
    'class_overrides' => [
        'h1' => 'ds-h1',
        'link' => 'ds-a" onclick="alert(1)',
        'code_inline' => 'ds-code',
    ],
]);
assertTrue(
    is_string($customHtml)
    && str_contains($customHtml, '<h1 id="custom" class="ds-h1">Custom</h1>')
    && str_contains($customHtml, '<code class="ds-code">code</code>')
    && str_contains($customHtml, 'class="ds-a&quot; onclick=&quot;alert(1)"')
    && !str_contains($customHtml, 'onclick="alert'),
    'render() applied class_overrides and HTML-escaped attribute values'
);

echo "\nAll scribbly-md PHP FFI smoke tests passed!\n";
