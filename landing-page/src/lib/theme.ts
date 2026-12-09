// Theme CSS (SPEC-016 AC-016-19, AC-016-27). The app's tokens only have a
// `:root[data-theme="dark"]` block (the app always sets data-theme). The website is light
// by default whatever the OS says (amendment 2026-12-09): dark only when the visitor chose it.

const DARK_BLOCK = /:root\[data-theme="dark"\]\s*\{([^}]*)\}/g;

export function themeCss(...sources: string[]): string {
  const css = sources.join("\n");
  return [
    css,
    `:root { color-scheme: only light; }`,
    `:root[data-theme="light"] { color-scheme: only light; }`,
    `:root[data-theme="dark"] { color-scheme: dark; }`,
  ].join("\n");
}

/** Minifies token CSS a little (comments, blank lines). */
export const compactCss = (css: string): string =>
  css
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\s*\n\s*/g, "")
    .replace(/\s{2,}/g, " ");

/** `--name: value;` declarations of the light (`:root {`) block. */
export function lightTokens(css: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const block of css.matchAll(/(?:^|\n):root\s*\{([^}]*)\}/g)) {
    for (const d of block[1].matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) out[d[1]] = d[2].trim();
  }
  return out;
}

/** `--name: value;` declarations of the dark block. */
export function darkTokens(css: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const block of css.matchAll(DARK_BLOCK)) {
    for (const d of block[1].matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) out[d[1]] = d[2].trim();
  }
  return out;
}

/**
 * Inline script that applies the saved theme before first paint (no flash, AC-016-27) and
 * marks JavaScript as available (`.js`), which enables animations (AC-016-24).
 */
export const PREPAINT_SCRIPT = `(function(){var d=document.documentElement;d.classList.add("js");try{var t=localStorage.getItem("ft-theme");if(t==="light"||t==="dark")d.dataset.theme=t}catch(e){}})();`;
