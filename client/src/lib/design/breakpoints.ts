// SPEC-028: the single source of the layout thresholds (CSS pixels of the webview viewport).
// CSS `@media` queries repeat these numbers; AC-028-02 locks them with a source scan.

export const BP = { medium: 640, wide: 900, short: 600 } as const;

export type LayoutMode = "wide" | "medium" | "narrow";

/** Width tier: wide >= 900, medium 640..899, narrow < 640. */
export function layoutFor(width: number): LayoutMode {
  if (width >= BP.wide) return "wide";
  if (width >= BP.medium) return "medium";
  return "narrow";
}

/** Short tier: viewport height below 600px. */
export function isShort(height: number): boolean {
  return height < BP.short;
}

/** Media queries mirroring `layoutFor` / `isShort` (used by the layout store). */
export const MQ = {
  medium: `(min-width: ${BP.medium}px)`,
  wide: `(min-width: ${BP.wide}px)`,
  short: `(max-height: ${BP.short - 0.02}px)`,
} as const;
