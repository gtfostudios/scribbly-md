/**
 * Zero-dependency WebAssembly loader for `scribbly_md.wasm` (`wasm32-unknown-unknown`).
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

  function withInput(str, fn) {
    const bytes = encoder.encode(str);
    const ptr = bytes.length ? exp.scribbly_md_wasm_alloc(bytes.length) : 0;
    try {
      if (bytes.length) {
        new Uint8Array(exp.memory.buffer, ptr, bytes.length).set(bytes);
      }
      const err = fn(ptr, bytes.length);
      if (err !== 0) {
        throw new Error(`scribbly-md WASM error code ${err}`);
      }
      const outPtr = exp.scribbly_md_wasm_result_ptr();
      const outLen = exp.scribbly_md_wasm_result_len();
      if (!outLen) return '';
      return decoder.decode(new Uint8Array(exp.memory.buffer, outPtr, outLen));
    } finally {
      if (ptr && bytes.length) {
        exp.scribbly_md_wasm_dealloc(ptr, bytes.length);
      }
    }
  }

  return {
    render(markdown, options = null) {
      if (!options) {
        return withInput(markdown, (ptr, len) => exp.scribbly_md_wasm_render(ptr, len, 0, 0));
      }
      const optBytes = encoder.encode(JSON.stringify(options));
      const optPtr = exp.scribbly_md_wasm_alloc(optBytes.length);
      try {
        new Uint8Array(exp.memory.buffer, optPtr, optBytes.length).set(optBytes);
        return withInput(markdown, (ptr, len) =>
          exp.scribbly_md_wasm_render(ptr, len, optPtr, optBytes.length)
        );
      } finally {
        exp.scribbly_md_wasm_dealloc(optPtr, optBytes.length);
      }
    },
    plainText(markdown) {
      return withInput(markdown, (ptr, len) => exp.scribbly_md_wasm_plain_text(ptr, len));
    },
    toc(markdown) {
      const json = withInput(markdown, (ptr, len) => exp.scribbly_md_wasm_toc_json(ptr, len));
      return JSON.parse(json || '[]');
    },
    frontmatter(markdown) {
      const json = withInput(markdown, (ptr, len) => exp.scribbly_md_wasm_frontmatter_json(ptr, len));
      return JSON.parse(json || 'null');
    },
    normalize(markdown) {
      return withInput(markdown, (ptr, len) => exp.scribbly_md_wasm_normalize(ptr, len));
    },
  };
}
