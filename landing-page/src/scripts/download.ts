// Swaps the main download button to the visitor's OS (AC-016-14). Static HTML already
// links every installer, so nothing breaks without JavaScript.
import { detectArch, detectOs } from "../lib/os";
import type { Arch, Os } from "../data/downloads";

interface UAData {
  platform?: string;
  getHighEntropyValues?: (hints: string[]) => Promise<{ architecture?: string }>;
}

export interface Target {
  os: Os;
  arch: Arch;
  url: string;
  label: string;
  arch_label: string;
}

/** Visitor OS + architecture (architecture only when the browser tells us). */
export async function visitor(nav: Pick<Navigator, "userAgent">): Promise<{ os: Os | null; arch?: Arch }> {
  const uad = (nav as Navigator & { userAgentData?: UAData }).userAgentData;
  const os = detectOs(nav.userAgent, uad?.platform ?? "");
  let arch: Arch | undefined;
  if (os === "macos" && uad?.getHighEntropyValues) {
    try {
      arch = detectArch((await uad.getHighEntropyValues(["architecture"])).architecture);
    } catch {
      arch = undefined;
    }
  }
  return { os, arch };
}

/**
 * Every `[data-dl]` block holds a JSON list of targets in `data-targets`. The primary
 * link `[data-dl-primary]` becomes the visitor's build; `[data-dl-os]` links for that OS
 * are hidden from the "also for" list.
 */
export async function enhanceDownloads(doc: Document, nav: Pick<Navigator, "userAgent">): Promise<void> {
  const blocks = doc.querySelectorAll<HTMLElement>("[data-dl]");
  if (!blocks.length) return;
  const { os, arch } = await visitor(nav);
  if (!os) return;
  for (const block of blocks) {
    const targets = JSON.parse(block.dataset.targets ?? "[]") as Target[];
    const pick =
      targets.find((t) => t.os === os && (!arch || t.arch === arch)) ?? targets.find((t) => t.os === os);
    if (!pick) continue;
    block.dataset.detected = os;
    const primary = block.querySelector<HTMLAnchorElement>("[data-dl-primary]");
    if (primary) {
      // Hero buttons lead to the Download page; the Download page links the installer.
      primary.href = primary.dataset.page || pick.url;
      primary.dataset.os = os;
      const label = primary.querySelector("[data-dl-label]");
      if (label) label.textContent = pick.label;
      const archEl = primary.querySelector("[data-dl-arch]");
      if (archEl) archEl.textContent = pick.arch_label;
      primary.querySelectorAll<SVGElement>("[data-os-icon]").forEach((svg) => {
        svg.style.display = svg.dataset.osIcon === os ? "block" : "none";
      });
    }
    block.querySelectorAll<HTMLElement>("[data-dl-os]").forEach((el) => {
      el.hidden = el.dataset.dlOs === os;
    });
  }
}
