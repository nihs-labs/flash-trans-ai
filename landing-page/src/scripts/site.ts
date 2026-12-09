// Small progressive enhancements shared by every page. The page is fully readable
// without this script (AC-016-01).
import { bindThemeButton } from "../lib/theme-toggle";
import { enhanceDownloads } from "./download";

const root = document.documentElement;
root.classList.add("reveal-ready");
let storage: Storage | null;
try {
  storage = localStorage;
} catch {
  storage = null;
}

// Theme switch (AC-016-27). Guarded so an old browser can never stop the reveal below.
try {
  const btn = document.getElementById("theme-toggle");
  if (btn instanceof HTMLButtonElement) {
    bindThemeButton(btn, { root, storage });
  }
} catch {
  /* theme button stays at its server-rendered label */
}

// Transparent nav over the hero, frosted once the page scrolls.
const nav = document.querySelector("header.nav");
if (nav) {
  const navSync = () => nav.classList.toggle("scrolled", scrollY > 24);
  addEventListener("scroll", navSync, { passive: true });
  navSync();
}

// Reveal on scroll (AC-016-23): fade + 16px slide, once per element.
const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
const items = document.querySelectorAll(".reveal");
if (reduce || !("IntersectionObserver" in window)) {
  items.forEach((el) => el.classList.add("in"));
} else {
  const io = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (e.isIntersecting) {
          e.target.classList.add("in");
          io.unobserve(e.target);
        }
      }
    },
    { rootMargin: "0px 0px -8% 0px" },
  );
  items.forEach((el) => io.observe(el));
}

// Download buttons follow the visitor's OS (AC-016-14, AC-016-21).
void enhanceDownloads(document, navigator);
