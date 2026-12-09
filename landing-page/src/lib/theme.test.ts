// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it, vi } from "vitest";
import { PREPAINT_SCRIPT, themeCss } from "./theme";
import { bindThemeButton, currentTheme, STORAGE_KEY, toggleTheme, type ThemeEnv } from "./theme-toggle";

const here = dirname(fileURLToPath(import.meta.url));
const appTokens = readFileSync(resolve(here, "../shared/tokens.css"), "utf8");

function env(saved: string | null = null): ThemeEnv & { store: Map<string, string> } {
  const store = new Map<string, string>();
  if (saved) store.set(STORAGE_KEY, saved);
  const root = document.createElement("html");
  return {
    root,
    store,
    storage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => void store.set(k, v) },
  };
}

describe("theme switch", () => {
  it("AC-016-27: nothing saved => light (the OS setting is ignored)", () => {
    expect(currentTheme(env())).toBe("light");
    const e = env("dark");
    e.root.dataset.theme = "dark"; // what the pre-paint script does with a saved choice
    expect(currentTheme(e)).toBe("dark");
  });

  it("AC-016-27: toggles light ↔ dark without reload and remembers it in localStorage", () => {
    const e = env();
    expect(toggleTheme(e)).toBe("dark");
    expect(e.root.dataset.theme).toBe("dark");
    expect(e.store.get(STORAGE_KEY)).toBe("dark");
    expect(toggleTheme(e)).toBe("light");
    expect(e.store.get(STORAGE_KEY)).toBe("light");
    expect(document.cookie).toBe("");
  });

  it("AC-016-27: the button label says which theme it switches to and works with the keyboard", () => {
    const e = env();
    const btn = document.createElement("button");
    btn.dataset.toDark = "To dark";
    btn.dataset.toLight = "To light";
    document.body.append(btn);
    bindThemeButton(btn, e);
    expect(btn.getAttribute("aria-label")).toBe("To dark");
    expect(btn.title).toBe("To dark");
    btn.focus();
    btn.click(); // Enter / Space on a <button> fire click
    expect(e.root.dataset.theme).toBe("dark");
    expect(e.store.get(STORAGE_KEY)).toBe("dark");
    expect(btn.getAttribute("aria-label")).toBe("To light");
  });

  it("AC-016-27: the pre-paint script applies the saved theme before first paint", () => {
    localStorage.setItem(STORAGE_KEY, "dark");
    new Function(PREPAINT_SCRIPT)();
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(document.documentElement.classList.contains("js")).toBe(true);
    localStorage.clear();
  });

  it("AC-016-27: storage failures never break the switch", () => {
    const e = env();
    e.storage = {
      getItem: () => null,
      setItem: vi.fn(() => {
        throw new Error("quota");
      }),
    };
    expect(toggleTheme(e)).toBe("dark");
  });

  it("AC-016-27: themeCss has no prefers-color-scheme and forces only light unless dark is chosen", () => {
    const css = themeCss(appTokens);
    expect(css).not.toContain("prefers-color-scheme");
    expect(css).toMatch(/:root \{ color-scheme: only light; \}/);
    expect(css).toMatch(/:root\[data-theme="light"\] \{ color-scheme: only light; \}/);
    expect(css).toMatch(/:root\[data-theme="dark"\] \{ color-scheme: dark; \}/);
  });
});
