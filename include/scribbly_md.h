#ifndef SCRIBBLY_MD_H
#define SCRIBBLY_MD_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    char *ptr;
    size_t len;
    uint32_t err;
} ScribblyMdResult;

#define SCRIBBLY_MD_ABI_VERSION 5u

#define SCRIBBLY_FLAG_UTILITY               (1u << 0)
#define SCRIBBLY_FLAG_SOFT_BREAKS           (1u << 1)
#define SCRIBBLY_FLAG_AUTO_EMBEDS           (1u << 2)
#define SCRIBBLY_FLAG_AUTOLINK_URLS         (1u << 3)
#define SCRIBBLY_FLAG_SYNTAX_HIGHLIGHT      (1u << 4)
#define SCRIBBLY_FLAG_HEADING_IDS           (1u << 5)
#define SCRIBBLY_FLAG_ALLOW_EXTERNAL_IMAGES (1u << 6)
#define SCRIBBLY_FLAG_SMART_PUNCTUATION     (1u << 7)
#define SCRIBBLY_FLAG_FRONTMATTER           (1u << 8)
#define SCRIBBLY_FLAG_MATH                  (1u << 9)
#define SCRIBBLY_FLAG_DEFINITION_LISTS      (1u << 10)
#define SCRIBBLY_FLAG_SUB_SUP               (1u << 11)
#define SCRIBBLY_FLAG_WIKILINKS             (1u << 12)
#define SCRIBBLY_FLAG_ALLOW_LOCAL_IMAGES    (1u << 13)
#define SCRIBBLY_FLAG_SPOILERS              (1u << 14)
#define SCRIBBLY_FLAG_EMOJI_SHORTCODES      (1u << 15)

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

#ifdef __cplusplus
}
#endif

#endif /* SCRIBBLY_MD_H */
