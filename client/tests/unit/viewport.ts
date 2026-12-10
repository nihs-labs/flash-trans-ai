// Test helper (SPEC-028 §7): fake `matchMedia` driven by a viewport size.
import { vi } from "vitest";
import { flushSync } from "svelte";

type Listener = (e: { matches: boolean }) => void;
const queries = new Set<{ query: string; listeners: Set<Listener>; matches: boolean }>();
let size = { w: 1000, h: 800 };

function evaluate(query: string): boolean {
  const checks = [...query.matchAll(/\((min|max)-(width|height):\s*([\d.]+)px\)/g)];
  if (checks.length === 0) return false;
  return checks.every(([, kind, dim, n]) => {
    const v = dim === "width" ? size.w : size.h;
    return kind === "min" ? v >= Number(n) : v <= Number(n);
  });
}

export function installViewport(w = 1000, h = 800): void {
  size = { w, h };
  queries.clear();
  vi.stubGlobal("matchMedia", (query: string) => {
    const q = { query, listeners: new Set<Listener>(), matches: evaluate(query) };
    queries.add(q);
    return {
      get matches() {
        return q.matches;
      },
      media: query,
      addEventListener: (_: string, l: Listener) => q.listeners.add(l),
      removeEventListener: (_: string, l: Listener) => q.listeners.delete(l),
      addListener: (l: Listener) => q.listeners.add(l),
      removeListener: (l: Listener) => q.listeners.delete(l),
      dispatchEvent: () => true,
      onchange: null,
    };
  });
}

/** Resizes the fake viewport and fires `change` on every query whose result changed. */
export function mockViewport(w: number, h = size.h): void {
  size = { w, h };
  Object.defineProperty(window, "innerWidth", { value: w, configurable: true });
  Object.defineProperty(window, "innerHeight", { value: h, configurable: true });
  for (const q of queries) {
    const next = evaluate(q.query);
    if (next !== q.matches) {
      q.matches = next;
      for (const l of q.listeners) l({ matches: next });
    }
  }
  flushSync();
}
