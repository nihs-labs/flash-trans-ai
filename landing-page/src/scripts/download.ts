// Download buttons in the browser (AC-016-14, AC-016-77..83).
// - Download page: three OS selector buttons switch the main button to that OS (no download, no
//   navigation, the choice lives only in the URL as `?os=`). Without JavaScript the selectors are
//   anchors to the table rows, which hold the real download links.
// - Home page buttons: the main button leads to the Download page for the visitor's OS.
// Nothing is stored or sent: no storage, cookie or network call.
import { detectOs } from "../lib/os";
import type { Arch, Os } from "../data/downloads";

export interface Target {
  os: Os;
  arch: Arch;
  url: string;
  label: string;
  arch_label: string;
  /** Main installer of its OS. */
  primary?: boolean;
}

const OSES: Os[] = ["macos", "windows", "linux"];
const isOs = (x: unknown): x is Os => OSES.includes(x as Os);

/** Visitor OS from the User-Agent (no architecture: Safari says Intel on every Mac, AC-016-81). */
export function visitor(nav: Pick<Navigator, "userAgent">): { os: Os | null } {
  const uad = (nav as Navigator & { userAgentData?: { platform?: string } }).userAgentData;
  return { os: detectOs(nav.userAgent, uad?.platform ?? "") };
}

/** `?os=` of the page when it names a known OS. */
function osFromSearch(search: string): Os | null {
  const v = new URLSearchParams(search).get("os");
  return isOs(v) ? v : null;
}

const targetFor = (targets: Target[], os: Os): Target | undefined =>
  targets.find((t) => t.os === os && t.primary) ?? targets.find((t) => t.os === os);

function show(primary: HTMLAnchorElement, target: Target, href: string): void {
  primary.href = href;
  primary.dataset.os = target.os;
  const label = primary.querySelector("[data-dl-label]");
  if (label) label.textContent = target.label;
  const arch = primary.querySelector("[data-dl-arch]");
  if (arch) arch.textContent = target.arch_label;
  primary.querySelectorAll<SVGElement>("[data-os-icon]").forEach((svg) => {
    svg.style.display = svg.dataset.osIcon === target.os ? "block" : "none";
  });
}

function enhancePage(
  block: HTMLElement,
  targets: Target[],
  os: Os,
  doc: Document,
  loc: Pick<Location, "hash">,
) {
  const primary = block.querySelector<HTMLAnchorElement>("[data-dl-primary]");
  const selects = [...block.querySelectorAll<HTMLElement>("[data-dl-select]")];
  const select = (next: Os) => {
    const target = targetFor(targets, next);
    if (!target || !primary) return;
    show(primary, target, target.url);
    block.dataset.selected = next;
    for (const b of selects) b.setAttribute("aria-pressed", String(b.dataset.dlSelect === next));
  };
  select(os);
  const choose = (next: Os) => {
    select(next);
    doc.defaultView?.history.replaceState(null, "", `?os=${next}${loc.hash}`);
  };
  for (const b of selects) {
    const next = b.dataset.dlSelect;
    if (!isOs(next)) continue;
    b.addEventListener("click", (e) => {
      e.preventDefault();
      choose(next);
    });
    b.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      e.preventDefault();
      choose(next);
    });
  }
}

function enhanceLink(block: HTMLElement, targets: Target[], os: Os) {
  const target = targetFor(targets, os);
  const primary = block.querySelector<HTMLAnchorElement>("[data-dl-primary]");
  if (!target || !primary) return;
  block.dataset.detected = os;
  // The Download page then opens on this OS.
  show(primary, target, `${primary.dataset.page ?? ""}?os=${os}`);
  block.querySelectorAll<HTMLElement>("[data-dl-os]").forEach((el) => {
    el.hidden = el.dataset.dlOs === os;
  });
}

/** Every `[data-dl]` block holds its targets as JSON in `data-targets`. */
export function enhanceDownloads(
  doc: Document,
  nav: Pick<Navigator, "userAgent">,
  loc: Pick<Location, "search" | "hash"> = doc.defaultView?.location ?? { search: "", hash: "" },
): void {
  const blocks = doc.querySelectorAll<HTMLElement>("[data-dl]");
  if (!blocks.length) return;
  const seen = visitor(nav).os;
  for (const block of blocks) {
    const targets = JSON.parse(block.dataset.targets ?? "[]") as Target[];
    const page =
      (block.dataset.variant ?? (block.querySelector("[data-dl-primary][data-page]") ? "hero" : "page")) ===
      "page";
    if (page) enhancePage(block, targets, osFromSearch(loc.search) ?? seen ?? "macos", doc, loc);
    else if (seen) enhanceLink(block, targets, seen);
  }
}
