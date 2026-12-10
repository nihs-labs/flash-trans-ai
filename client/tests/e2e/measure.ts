// Layout measurements shared by the SPEC-028 and SPEC-030 specs (AC-028-16 / 17).
import type { Page } from "@playwright/test";

/** AC-028-16 / 17 measurements for the current viewport. */
export async function measure(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const out: string[] = [];
    const W = window.innerWidth;
    const se = document.scrollingElement as HTMLElement;
    if (se.scrollWidth > se.clientWidth) out.push(`page scrollWidth ${se.scrollWidth} > ${se.clientWidth}`);
    const main = document.querySelector("main") as HTMLElement | null;
    if (main && main.scrollWidth > main.clientWidth)
      out.push(`main scrollWidth ${main.scrollWidth} > ${main.clientWidth}`);
    const visible = (el: Element) => {
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      return r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none";
    };
    const sel = "button, a, input, select, textarea, [role=tab], .card, label";
    const els = [...document.querySelectorAll(sel)].filter(visible);
    for (const el of els) {
      const r = el.getBoundingClientRect();
      // inside a scroll container (e.g. a list): only the clipped box matters, skip
      if (r.left < -0.5 || r.right > W + 0.5) {
        out.push(
          `${el.tagName.toLowerCase()}.${(el as HTMLElement).className} "${(el.textContent ?? "").trim().slice(0, 30)}" x=${r.left.toFixed(1)}..${r.right.toFixed(1)}`,
        );
      }
    }
    // AC-028-17: no two sibling buttons overlap; button labels stay on one line
    const buttons = [...document.querySelectorAll("button.btn, .tabs button, nav a")].filter(visible);
    for (const b of buttons) {
      if (b.matches("button.btn") && b.getBoundingClientRect().height > 40.5) {
        out.push(
          `tall button "${(b.textContent ?? "").trim().slice(0, 30)}" h=${b.getBoundingClientRect().height}`,
        );
      }
    }
    // Labels of buttons / tabs / nav links are never cut (identity labels use ellipsis on purpose, AC-028-35)
    for (const b of els.filter((e) => e.matches("button, [role=tab], nav a, label"))) {
      const cs = getComputedStyle(b);
      // only ellipsis labels are exempt; overflow: visible text spilling out of a nowrap button is a break too
      if (cs.textOverflow === "ellipsis") continue;
      if (b.scrollWidth > b.clientWidth + 1)
        out.push(
          `clipped label "${(b.textContent ?? "").trim().slice(0, 30)}" ${b.scrollWidth}>${b.clientWidth}`,
        );
    }
    // Serves AC-028-05 / AC-028-08: the sidebar exists from 640px up, the bottom bar below
    const aside = document.querySelector("aside");
    if (document.querySelector("[data-testid=app-shell]")) {
      const sideShown = !!aside && visible(aside);
      if (sideShown === W < 640) out.push(`sidebar ${sideShown ? "shown" : "hidden"} at W=${W}`);
    }
    const byParent = new Map<Element, Element[]>();
    for (const b of buttons) {
      const p = b.parentElement;
      if (p) byParent.set(p, [...(byParent.get(p) ?? []), b]);
    }
    for (const group of byParent.values()) {
      for (let i = 0; i < group.length; i++) {
        for (let j = i + 1; j < group.length; j++) {
          const a = group[i].getBoundingClientRect();
          const b = group[j].getBoundingClientRect();
          const ix = Math.min(a.right, b.right) - Math.max(a.left, b.left);
          const iy = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
          if (ix > 1 && iy > 1)
            out.push(
              `overlap "${(group[i].textContent ?? "").trim()}" / "${(group[j].textContent ?? "").trim()}"`,
            );
        }
      }
    }
    return out;
  });
}
