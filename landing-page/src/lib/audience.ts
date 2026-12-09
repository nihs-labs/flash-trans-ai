// "Who it's for" cards (SPEC-016 §3, AC-016-31, AC-016-36). IT cards come first; the only card
// about games / video is the last one and carries the honest speed note (product.latencyNote).
import { product } from "../data/product";
import type { Lang } from "../i18n/langs";
import { ui } from "../i18n/ui";

export function audienceItems(lang: Lang): [string, string][] {
  const items = ui(lang).audience.items;
  return items.map(([title, text], i) => [
    title,
    i === items.length - 1 ? `${text} ${product.latencyNote[lang]}` : text,
  ]);
}
