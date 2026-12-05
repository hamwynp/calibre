export const $ = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

const PUNCT: Record<string, [string, string]> = {
  Minus: ["-", "_"],
  Equal: ["=", "+"],
  Slash: ["/", "?"],
  Comma: [",", "<"],
  Period: [".", ">"],
};

/**
 * The key of a shortcut, read as on a US layout when the active layout types something else
 * (Persian, Russian, Greek...): `h` stays `h` whatever letter the key writes. Keys that already
 * give plain ASCII, and named keys (Enter, ArrowLeft...), are returned as they are.
 */
export function keyOf(e: Pick<KeyboardEvent, "key" | "code" | "shiftKey">): string {
  const k = e.key;
  if (k.length !== 1 || k.charCodeAt(0) < 128) return k;
  const c = e.code;
  if (/^Key[A-Z]$/.test(c)) return e.shiftKey ? c.slice(3) : c.slice(3).toLowerCase();
  if (/^Digit\d$/.test(c) && !e.shiftKey) return c.slice(5);
  const p = PUNCT[c];
  return p ? p[e.shiftKey ? 1 : 0] : k;
}
