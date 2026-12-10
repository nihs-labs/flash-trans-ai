// SPEC-011 — design system checks.
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { fireEvent, render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/models") } }));

import Icon from "$lib/icons/Icon.svelte";
import { ICON_NAMES } from "$lib/icons/paths";
import AppShell from "$lib/components/AppShell.svelte";
import ThemeSwitch from "$lib/components/ThemeSwitch.svelte";
import ModelCard from "$lib/components/ModelCard.svelte";
import { settings } from "$lib/settings.svelte";
import { createRawSnippet } from "svelte";

const ROOT = join(__dirname, "..", "..");

function walk(dir: string, match: (f: string) => boolean, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) walk(full, match, out);
    else if (match(name)) out.push(full);
  }
  return out;
}

beforeEach(() => {
  invoke.mockReset();
});

describe("SPEC-011 design system", () => {
  it("AC-011-01: no third-party icon package is installed", () => {
    const pkg = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8"));
    const deps = Object.keys({ ...pkg.dependencies, ...pkg.devDependencies });
    const banned = [
      /lucide/,
      /heroicons/,
      /^@tabler\/icons/,
      /^@mdi\//,
      /iconify/,
      /fortawesome/,
      /phosphor/,
      /material-icons/,
      /material-symbols/,
      /remixicon/,
      /feather-icons/,
      /bootstrap-icons/,
    ];
    expect(deps.filter((d) => banned.some((b) => b.test(d)))).toEqual([]);
  });

  it("AC-011-02: every icon renders a 24×24 aria-hidden svg", () => {
    expect(ICON_NAMES.length).toBeGreaterThanOrEqual(18);
    for (const name of ICON_NAMES) {
      const { container, unmount } = render(Icon, { name });
      const svg = container.querySelector("svg");
      expect(svg, name).not.toBeNull();
      expect(svg!.getAttribute("viewBox")).toBe("0 0 24 24");
      expect(svg!.getAttribute("aria-hidden")).toBe("true");
      expect(svg!.children.length, name).toBeGreaterThan(0);
      unmount();
    }
  });

  it("AC-011-03: sidebar has logo and nav items with icons; current page marked", () => {
    render(AppShell, {
      version: "0.1.0",
      children: createRawSnippet(() => ({ render: () => "<p>x</p>" })),
    });
    expect(screen.getByRole("img", { name: "FlashTransAI" })).toBeInTheDocument();
    // Wordmark: "FlashTrans" + "AI" badge.
    const wordmark = screen.getByLabelText("FlashTransAI", { selector: ".wordmark" });
    expect(wordmark).toHaveTextContent("FlashTransAI");
    expect(wordmark.querySelector(".ai")).toHaveTextContent("AI");
    const nav = screen.getByRole("navigation", { name: "Điều hướng chính" });
    const links = [...nav.querySelectorAll("a")];
    // "Từ điển" added by SPEC-014, "Lịch sử" by SPEC-009.
    expect(links.map((a) => a.textContent?.trim())).toEqual([
      "Dịch",
      "Từ điển",
      "Lịch sử",
      "Thư viện",
      "Cài đặt",
    ]);
    for (const a of links) expect(a.querySelector("svg[data-icon]")).not.toBeNull();
    expect(screen.getByRole("link", { name: "Thư viện" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("link", { name: "Dịch" })).not.toHaveAttribute("aria-current");
  });

  it("AC-011-05: model cards show kind illustration and language tags", () => {
    render(ModelCard, {
      model: {
        id: "m",
        name: "Qwen3 1.7B",
        kind: "translate",
        runtime: "llama.cpp",
        languages: ["vi", "en", "ja"],
        size_bytes: 1,
        ram_required_mb: 2000,
        license: "Apache-2.0",
        commercial_use: true,
        description: "",
        fit: "ok",
        status: "active",
        replaced_by: null,
        state: { status: "not_installed" },
        state_version: 1,
        active: false,
      },
      onaction: () => {},
    });
    expect(screen.getByTestId("kind-art")).toHaveAttribute("data-kind", "translate");
    for (const t of ["VI", "EN", "JA"]) expect(screen.getByText(t)).toBeInTheDocument();
  });

  it.skipIf(!existsSync(join(ROOT, "build")))(
    "AC-011-06: built frontend has no external font or stylesheet URLs",
    () => {
      const files = walk(join(ROOT, "build"), (f) => /\.(html|css|js)$/.test(f));
      expect(files.length).toBeGreaterThan(0);
      const offenders = files.filter((f) => {
        const text = readFileSync(f, "utf8");
        return (
          /https?:\/\/(fonts\.googleapis|fonts\.gstatic|use\.typekit|cdn\.jsdelivr|unpkg|cdnjs)/.test(text) ||
          /@import\s+url\(\s*["']?https?:/.test(text)
        );
      });
      expect(offenders).toEqual([]);
    },
  );

  it("AC-011-07: no hard-coded hex colours in Svelte components", () => {
    const files = walk(join(ROOT, "src"), (f) => f.endsWith(".svelte"));
    const offenders = files.filter((f) =>
      /#[0-9a-fA-F]{3,8}\b/.test(readFileSync(f, "utf8").replace(/&#\d+;/g, "")),
    );
    expect(offenders).toEqual([]);
  });

  it("AC-011-11: theme switch has 3 icon-only buttons and saves the choice", async () => {
    invoke.mockImplementation(async (cmd: string, args: { patch?: { appearance?: { theme: string } } }) => {
      if (cmd === "settings_update") {
        return { appearance: { theme: args.patch!.appearance!.theme } };
      }
      throw new Error(cmd);
    });
    settings.set({ appearance: { theme: "system" } } as never);
    render(ThemeSwitch);
    const group = screen.getByRole("group", { name: "Giao diện" });
    const buttons = [...group.querySelectorAll("button")];
    expect(buttons.map((b) => b.getAttribute("aria-label"))).toEqual(["Theo hệ thống", "Sáng", "Tối"]);
    for (const b of buttons) expect(b.textContent?.trim()).toBe("");
    expect(screen.getByRole("button", { name: "Theo hệ thống" })).toHaveAttribute("aria-pressed", "true");

    await fireEvent.click(screen.getByRole("button", { name: "Tối" }));
    expect(invoke).toHaveBeenCalledWith("settings_update", { patch: { appearance: { theme: "dark" } } });
    expect(await screen.findByRole("button", { name: "Tối", pressed: true })).toBeInTheDocument();
    expect(document.documentElement.dataset.theme).toBe("dark");
  });
});
