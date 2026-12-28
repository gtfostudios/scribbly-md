/**
 * Zero-dependency WebAssembly loader for `scribbly_md.wasm` (`wasm32-unknown-unknown`).
 * Reuses a persistent Wasm linear-memory input buffer across calls to avoid per-keystroke
 * alloc/dealloc churn in live Markdown editors.
 *
 * Usage:
 *   import { loadScribblyMd } from './scribbly-md.js';
 *   const md = await loadScribblyMd('/assets/scribbly_md.wasm');
 *   const html = md.render('# Hello **WASM**', { output_style: 'semantic' });
 */
const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8');

export async function loadScribblyMd(wasmUrl) {
  const response = await fetch(wasmUrl);
  const { instance } = WebAssembly.instantiateStreaming
    ? await WebAssembly.instantiateStreaming(response, {})
    : await WebAssembly.instantiate(await response.arrayBuffer(), {});

  const exp = instance.exports;

  // Persistent reusable input buffer in Wasm linear memory
  let scratchPtr = 0;
  let scratchCap = 0;

  function ensureInput(str) {
    const bytes = encoder.encode(str);
    if (bytes.length === 0) return [0, 0];
    if (bytes.length > scratchCap) {
      if (scratchPtr && scratchCap) {
        exp.scribbly_md_wasm_dealloc(scratchPtr, scratchCap);
      }
      const nextCap = Math.max(bytes.length, scratchCap * 2, 4096);
      scratchPtr = exp.scribbly_md_wasm_alloc(nextCap);
      scratchCap = nextCap;
    }
    new Uint8Array(exp.memory.buffer, scratchPtr, bytes.length).set(bytes);
    return [scratchPtr, bytes.length];
  }

  function readResult(err) {
    if (err !== 0) {
      throw new Error(`scribbly-md WASM error code ${err}`);
    }
    const outPtr = exp.scribbly_md_wasm_result_ptr();
    const outLen = exp.scribbly_md_wasm_result_len();
    if (!outLen) return '';
    return decoder.decode(new Uint8Array(exp.memory.buffer, outPtr, outLen));
  }

  return {
    render(markdown, options = null) {
      const [ptr, len] = ensureInput(markdown);
      if (!options) {
        return readResult(exp.scribbly_md_wasm_render(ptr, len, 0, 0));
      }
      const optBytes = encoder.encode(JSON.stringify(options));
      const optPtr = exp.scribbly_md_wasm_alloc(optBytes.length);
      try {
        new Uint8Array(exp.memory.buffer, optPtr, optBytes.length).set(optBytes);
        return readResult(exp.scribbly_md_wasm_render(ptr, len, optPtr, optBytes.length));
      } finally {
        exp.scribbly_md_wasm_dealloc(optPtr, optBytes.length);
      }
    },
    renderFlags(markdown, flags) {
      const [ptr, len] = ensureInput(markdown);
      return readResult(exp.scribbly_md_wasm_render_flags(ptr, len, flags >>> 0));
    },
    plainText(markdown) {
      const [ptr, len] = ensureInput(markdown);
      return readResult(exp.scribbly_md_wasm_plain_text(ptr, len));
    },
    toc(markdown) {
      const [ptr, len] = ensureInput(markdown);
      return JSON.parse(readResult(exp.scribbly_md_wasm_toc_json(ptr, len)) || '[]');
    },
    frontmatter(markdown) {
      const [ptr, len] = ensureInput(markdown);
      return JSON.parse(readResult(exp.scribbly_md_wasm_frontmatter_json(ptr, len)) || 'null');
    },
    normalize(markdown) {
      const [ptr, len] = ensureInput(markdown);
      return readResult(exp.scribbly_md_wasm_normalize(ptr, len));
    },
    highlightRanges(lang, code) {
      const [codePtr, codeLen] = ensureInput(code);
      if (!codeLen) return [];
      const langBytes = encoder.encode(lang || '');
      const langPtr = langBytes.length ? exp.scribbly_md_wasm_alloc(langBytes.length) : 0;
      try {
        if (langPtr) {
          new Uint8Array(exp.memory.buffer, langPtr, langBytes.length).set(langBytes);
        }
        return JSON.parse(
          readResult(
            exp.scribbly_md_wasm_highlight_ranges_json(langPtr, langBytes.length, codePtr, codeLen)
          ) || '[]'
        );
      } finally {
        if (langPtr) {
          exp.scribbly_md_wasm_dealloc(langPtr, langBytes.length);
        }
      }
    },
    dispose() {
      if (scratchPtr && scratchCap) {
        exp.scribbly_md_wasm_dealloc(scratchPtr, scratchCap);
        scratchPtr = 0;
        scratchCap = 0;
      }
    },
  };
}
