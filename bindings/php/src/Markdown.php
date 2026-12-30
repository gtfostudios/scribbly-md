<?php

declare(strict_types=1);

namespace Scribbly\Md;

/**
 * Standalone PHP 8.2+ FFI bindings for `libscribbly_md` (`SCRIBBLY_MD_ABI_VERSION = 5`).
 *
 * Resolution order:
 * 1. Preloaded PHP-FPM scope `FFI::scope('scribbly_md')` via `ffi.preload`.
 * 2. Explicit path passed to `Markdown::configure('/path/to/libscribbly_md.so')`.
 * 3. `SCRIBBLY_MD_LIB` environment variable.
 * 4. Standard system and build locations (`/usr/local/lib`, `/usr/lib`, `/usr/lib64`, `target/release`).
 */
final class Markdown
{
    public const int ABI_VERSION = 5;

    public const int FLAG_UTILITY               = 1 << 0;
    public const int FLAG_SOFT_BREAKS           = 1 << 1;
    public const int FLAG_AUTO_EMBEDS           = 1 << 2;
    public const int FLAG_AUTOLINK_URLS         = 1 << 3;
    public const int FLAG_SYNTAX_HIGHLIGHT      = 1 << 4;
    public const int FLAG_HEADING_IDS           = 1 << 5;
    public const int FLAG_ALLOW_EXTERNAL_IMAGES = 1 << 6;
    public const int FLAG_SMART_PUNCTUATION     = 1 << 7;
    public const int FLAG_FRONTMATTER           = 1 << 8;
    public const int FLAG_MATH                  = 1 << 9;
    public const int FLAG_DEFINITION_LISTS      = 1 << 10;
    public const int FLAG_SUB_SUP               = 1 << 11;
    public const int FLAG_WIKILINKS             = 1 << 12;
    public const int FLAG_ALLOW_LOCAL_IMAGES    = 1 << 13;
    public const int FLAG_SPOILERS              = 1 << 14;
    public const int FLAG_EMOJI_SHORTCODES      = 1 << 15;

    // Practical GFM + Docs defaults: semantic HTML5, no soft breaks, no auto embeds.
    private const int DEFAULT_FLAGS = self::FLAG_AUTOLINK_URLS
        | self::FLAG_SYNTAX_HIGHLIGHT
        | self::FLAG_HEADING_IDS
        | self::FLAG_FRONTMATTER
        | self::FLAG_SPOILERS
        | self::FLAG_EMOJI_SHORTCODES;

    /** @var array<string, int> */
    private const array FLAG_MAP = [
        'soft_breaks' => self::FLAG_SOFT_BREAKS,
        'auto_embeds' => self::FLAG_AUTO_EMBEDS,
        'autolink_urls' => self::FLAG_AUTOLINK_URLS,
        'syntax_highlight' => self::FLAG_SYNTAX_HIGHLIGHT,
        'heading_ids' => self::FLAG_HEADING_IDS,
        'allow_external_images' => self::FLAG_ALLOW_EXTERNAL_IMAGES,
        'smart_punctuation' => self::FLAG_SMART_PUNCTUATION,
        'frontmatter' => self::FLAG_FRONTMATTER,
        'math' => self::FLAG_MATH,
        'definition_lists' => self::FLAG_DEFINITION_LISTS,
        'sub_sup' => self::FLAG_SUB_SUP,
        'wikilinks' => self::FLAG_WIKILINKS,
        'allow_local_images' => self::FLAG_ALLOW_LOCAL_IMAGES,
        'spoilers' => self::FLAG_SPOILERS,
        'emoji_shortcodes' => self::FLAG_EMOJI_SHORTCODES,
    ];

    private const string CDEF = <<<'CDEF'
typedef struct {
    char *ptr;
    size_t len;
    uint32_t err;
} ScribblyMdResult;
uint32_t scribbly_md_abi_version(void);
ScribblyMdResult scribbly_md_render(const char *input, size_t input_len, const char *opts_json, size_t opts_len);
ScribblyMdResult scribbly_md_render_flags(const char *input, size_t input_len, uint32_t flags);
ScribblyMdResult scribbly_md_plain_text(const char *input, size_t input_len);
ScribblyMdResult scribbly_md_toc_json(const char *input, size_t input_len);
ScribblyMdResult scribbly_md_normalize(const char *input, size_t input_len);
ScribblyMdResult scribbly_md_chunks_json(const char *input, size_t input_len, size_t max_chars);
ScribblyMdResult scribbly_md_frontmatter_json(const char *input, size_t input_len);
ScribblyMdResult scribbly_md_highlight_ranges_json(const char *lang, size_t lang_len, const char *code, size_t code_len);
void scribbly_md_free(char *ptr, size_t len);
CDEF;

    private static ?\FFI $ffi = null;
    private static bool $ffiChecked = false;
    private static ?string $configuredLibPath = null;
    private static ?string $resolvedSource = null;

    public static function configure(?string $libraryPath): void
    {
        self::$configuredLibPath = $libraryPath !== null && trim($libraryPath) !== ''
            ? trim($libraryPath)
            : null;
        self::reset();
    }

    public static function reset(): void
    {
        self::$ffi = null;
        self::$ffiChecked = false;
        self::$resolvedSource = null;
    }

    public static function isAvailable(): bool
    {
        return self::getFfi() !== null;
    }

    public static function resolvedLibraryPath(): ?string
    {
        self::getFfi();
        return self::$resolvedSource;
    }

    public static function abiVersion(): ?int
    {
        $ffi = self::getFfi();
        return $ffi !== null ? (int)$ffi->scribbly_md_abi_version() : null;
    }

    /**
     * Render CommonMark + GFM + extensions to safe HTML.
     *
     * @param array{
     *   output_style?: 'semantic'|'utility',
     *   soft_breaks?: bool,
     *   auto_embeds?: bool,
     *   autolink_urls?: bool,
     *   syntax_highlight?: bool,
     *   heading_ids?: bool,
     *   allow_external_images?: bool,
     *   allow_local_images?: bool,
     *   smart_punctuation?: bool,
     *   frontmatter?: bool,
     *   math?: bool,
     *   definition_lists?: bool,
     *   sub_sup?: bool,
     *   wikilinks?: bool,
     *   spoilers?: bool,
     *   emoji_shortcodes?: bool,
     *   local_image_prefixes?: list<string>,
     *   image_host_allowlist?: list<string>,
     *   mentions?: array<string, array{username: string, href: string}>,
     *   class_overrides?: array<string, string>
     * } $options
     */
    public static function render(string $markdown, array $options = []): ?string
    {
        if ($markdown === '') {
            return '';
        }
        $ffi = self::getFfi();
        if ($ffi === null) {
            return null;
        }
        // Zero-JSON bitmask fast path whenever no string-list or map options are supplied
        $needsJson = (isset($options['mentions']) && $options['mentions'] !== [])
            || (isset($options['image_host_allowlist']) && $options['image_host_allowlist'] !== [])
            || (isset($options['local_image_prefixes']) && $options['local_image_prefixes'] !== [])
            || (isset($options['class_overrides']) && $options['class_overrides'] !== []);
        if (!$needsJson) {
            $flags = self::packFlags($options);
            return self::consume($ffi, $ffi->scribbly_md_render_flags($markdown, strlen($markdown), $flags));
        }
        $optsJson = json_encode($options, JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR);
        $res = $ffi->scribbly_md_render(
            $markdown,
            strlen($markdown),
            $optsJson,
            strlen($optsJson)
        );
        return self::consume($ffi, $res);
    }

    /**
     * Extract syntax-highlight byte ranges for use with the CSS Custom Highlight API.
     *
     * @return list<array{start: int, end: int, kind: string}>|null
     */
    public static function highlightRanges(string $lang, string $code): ?array
    {
        if ($code === '') {
            return [];
        }
        $ffi = self::getFfi();
        if ($ffi === null) {
            return null;
        }
        $json = self::consume($ffi, $ffi->scribbly_md_highlight_ranges_json($lang, strlen($lang), $code, strlen($code)));
        if ($json === null) {
            return null;
        }
        $decoded = json_decode($json, true, 16, JSON_THROW_ON_ERROR);
        return is_array($decoded) ? $decoded : null;
    }

    /**
     * @param array<string, mixed> $options
     */
    private static function packFlags(array $options): int
    {
        if ($options === []) {
            return self::DEFAULT_FLAGS;
        }
        $flags = self::DEFAULT_FLAGS;
        if (($options['output_style'] ?? 'semantic') === 'utility') {
            $flags |= self::FLAG_UTILITY;
        }
        foreach (self::FLAG_MAP as $key => $bit) {
            if (array_key_exists($key, $options)) {
                if ((bool)$options[$key]) {
                    $flags |= $bit;
                } else {
                    $flags &= ~$bit;
                }
            }
        }
        return $flags;
    }

    /**
     * Extract clean plain text from Markdown (ideal for TTS and full-text search indexes).
     */
    public static function plainText(string $markdown): ?string
    {
        if (trim($markdown) === '') {
            return '';
        }
        $ffi = self::getFfi();
        if ($ffi === null) {
            return null;
        }
        return self::consume($ffi, $ffi->scribbly_md_plain_text($markdown, strlen($markdown)));
    }

    /**
     * Extract deterministic heading outline (`level`, `id`, `text`) matching `render()` anchor IDs.
     *
     * @return list<array{level: int, id: string, text: string}>|null
     */
    public static function toc(string $markdown): ?array
    {
        if (trim($markdown) === '') {
            return [];
        }
        $ffi = self::getFfi();
        if ($ffi === null) {
            return null;
        }
        $json = self::consume($ffi, $ffi->scribbly_md_toc_json($markdown, strlen($markdown)));
        if ($json === null) {
            return null;
        }
        $decoded = json_decode($json, true, 64, JSON_THROW_ON_ERROR);
        return is_array($decoded) ? $decoded : null;
    }

    /**
     * Repair OCR/LLM Markdown (ragged tables, missing heading spaces, CRLF, BOM, unclosed code fences).
     */
    public static function normalize(string $markdown): ?string
    {
        if ($markdown === '') {
            return '';
        }
        $ffi = self::getFfi();
        if ($ffi === null) {
            return null;
        }
        return self::consume($ffi, $ffi->scribbly_md_normalize($markdown, strlen($markdown)));
    }

    /**
     * Extract leading YAML (`---`) or TOML (`+++`) frontmatter (`['format' => 'yaml'|'toml', 'raw' => string]`), or null if absent.
     *
     * @return array{format: string, raw: string}|null
     */
    public static function frontmatter(string $markdown): ?array
    {
        if (trim($markdown) === '') {
            return null;
        }
        $ffi = self::getFfi();
        if ($ffi === null) {
            return null;
        }
        $json = self::consume($ffi, $ffi->scribbly_md_frontmatter_json($markdown, strlen($markdown)));
        if ($json === null || $json === '' || $json === 'null') {
            return null;
        }
        $decoded = json_decode($json, true, 16, JSON_THROW_ON_ERROR);
        return is_array($decoded) ? $decoded : null;
    }

    /**
     * Split Markdown into heading-aware semantic RAG chunks.
     *
     * @return list<array<string, mixed>>|null
     */
    public static function chunks(string $markdown, int $maxChars = 1200): ?array
    {
        if (trim($markdown) === '') {
            return [];
        }
        $ffi = self::getFfi();
        if ($ffi === null) {
            return null;
        }
        $json = self::consume($ffi, $ffi->scribbly_md_chunks_json($markdown, strlen($markdown), max(200, $maxChars)));
        if ($json === null) {
            return null;
        }
        $decoded = json_decode($json, true, 64, JSON_THROW_ON_ERROR);
        return is_array($decoded) ? $decoded : null;
    }

    private static function consume(\FFI $ffi, object $res): ?string
    {
        $hasBuf = $res->ptr !== null && (int)$res->len > 0;
        if ((int)$res->err !== 0) {
            if ($hasBuf) {
                $ffi->scribbly_md_free($res->ptr, $res->len);
            }
            return null;
        }
        if (!$hasBuf) {
            return '';
        }
        try {
            return \FFI::string($res->ptr, (int)$res->len);
        } finally {
            $ffi->scribbly_md_free($res->ptr, $res->len);
        }
    }

    /**
     * @return list<string>
     */
    private static function candidateLibraryPaths(): array
    {
        $libName = match (PHP_OS_FAMILY) {
            'Windows' => 'scribbly_md.dll',
            'Darwin' => 'libscribbly_md.dylib',
            default => 'libscribbly_md.so',
        };
        $candidates = [];
        if (self::$configuredLibPath !== null) {
            $candidates[] = self::$configuredLibPath;
        }
        $envLib = getenv('SCRIBBLY_MD_LIB');
        if (is_string($envLib) && trim($envLib) !== '') {
            $candidates[] = trim($envLib);
        }
        $repoRoot = dirname(__DIR__, 3);
        $candidates[] = $repoRoot . '/target/release/' . $libName;
        $candidates[] = dirname(__DIR__) . '/lib/' . $libName;
        $candidates[] = '/usr/local/lib/' . $libName;
        $candidates[] = '/usr/lib/' . $libName;
        $candidates[] = '/usr/lib64/' . $libName;
        return array_values(array_unique($candidates));
    }

    private static function getFfi(): ?\FFI
    {
        if (self::$ffiChecked) {
            return self::$ffi;
        }
        self::$ffiChecked = true;
        if (!class_exists(\FFI::class, false)) {
            return null;
        }
        if (self::$configuredLibPath === null) {
            try {
                $scope = \FFI::scope('scribbly_md');
                if ((int)$scope->scribbly_md_abi_version() === self::ABI_VERSION) {
                    self::$ffi = $scope;
                    self::$resolvedSource = 'ffi.preload:scribbly_md';
                    return self::$ffi;
                }
            } catch (\Throwable) {
            }
        }
        foreach (self::candidateLibraryPaths() as $libPath) {
            if (!is_file($libPath) || !is_readable($libPath)) {
                continue;
            }
            try {
                $instance = \FFI::cdef(self::CDEF, $libPath);
                if ((int)$instance->scribbly_md_abi_version() === self::ABI_VERSION) {
                    self::$ffi = $instance;
                    self::$resolvedSource = $libPath;
                    return self::$ffi;
                }
            } catch (\Throwable $e) {
                error_log('[scribbly-md] FFI load failed for ' . $libPath . ': ' . $e->getMessage());
            }
        }
        return null;
    }
}
