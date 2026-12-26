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

uint32_t scribbly_md_abi_version(void);
ScribblyMdResult scribbly_md_render(const char *input, size_t input_len, const char *opts_json, size_t opts_len);
ScribblyMdResult scribbly_md_plain_text(const char *input, size_t input_len);
ScribblyMdResult scribbly_md_toc_json(const char *input, size_t input_len);
ScribblyMdResult scribbly_md_normalize(const char *input, size_t input_len);
ScribblyMdResult scribbly_md_chunks_json(const char *input, size_t input_len, size_t max_chars);
ScribblyMdResult scribbly_md_frontmatter_json(const char *input, size_t input_len);
void scribbly_md_free(char *ptr, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* SCRIBBLY_MD_H */
