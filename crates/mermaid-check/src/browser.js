// The browser globals Mermaid's bundle needs to load and parse outside a browser. With a document
// that has no `implementation`, DOMPurify reports itself unsupported and returns labels unchanged,
// which leaves Mermaid's parsers as they run in the page.
globalThis.window = globalThis;
globalThis.addEventListener = () => {};
const quiet = () => {};
globalThis.console = { log: quiet, info: quiet, warn: quiet, error: quiet, debug: quiet, trace: quiet };
globalThis.document = { nodeType: 9, createElement: () => ({}) };
globalThis.Element = function Element() {};

globalThis.TextEncoder = class TextEncoder {
  get encoding() {
    return 'utf-8';
  }

  encode(text = '') {
    const bytes = [];
    for (const symbol of String(text)) {
      const code = symbol.codePointAt(0);
      if (code < 0x80) bytes.push(code);
      else if (code < 0x800) bytes.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f));
      else if (code < 0x10000) bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
      else bytes.push(0xf0 | (code >> 18), 0x80 | ((code >> 12) & 0x3f), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
    }
    return new Uint8Array(bytes);
  }
};

globalThis.structuredClone = (value) => {
  const copies = new Map();
  const copy = (item) => {
    if (item === null || typeof item !== 'object') return item;
    if (copies.has(item)) return copies.get(item);
    if (item instanceof Date) return new Date(item.getTime());
    if (item instanceof RegExp) return new RegExp(item.source, item.flags);
    if (item instanceof Map) {
      const map = new Map();
      copies.set(item, map);
      for (const [key, entry] of item) map.set(copy(key), copy(entry));
      return map;
    }
    if (item instanceof Set) {
      const set = new Set();
      copies.set(item, set);
      for (const entry of item) set.add(copy(entry));
      return set;
    }
    const object = Array.isArray(item) ? [] : {};
    copies.set(item, object);
    for (const key of Object.keys(item)) object[key] = copy(item[key]);
    return object;
  };
  return copy(value);
};
