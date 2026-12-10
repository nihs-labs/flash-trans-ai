// SPEC-028 — responsive layout: unit-level checks (happy-dom does no layout; geometry is in tests/e2e).
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createRawSnippet, flushSync } from "svelte";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/history") } }));

import AppShell from "$lib/components/AppShell.svelte";
import ModelCard from "$lib/components/ModelCard.svelte";
import PinnedRegions from "$lib/components/PinnedRegions.svelte";
import { update, type UpdateView } from "$lib/update.svelte";
import { BP, isShort, layoutFor } from "$lib/design/breakpoints";
import { installViewport, mockViewport } from "./viewport";

const ROOT = join(__dirname, "..", "..");

function walk(dir: string, match: (f: string) => boolean, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) walk(full, match, out);
    else if (match(name)) out.push(full);
  }
  return out;
}

const UPDATE_VIEW: UpdateView = {
  current: "1.2.3",
  status: "up_to_date",
  latest: null,
  min_supported: null,
  message: null,
  release_notes: null,
  dismissed: false,
  just_updated_from: null,
  last_checked_ok_at: null,
  server_unreachable: false,
  download_url: null,
};

const text = (s: string) => createRawSnippet(() => ({ render: () => `<span>${s}</span>` }));

function shell(opts: Partial<{ version: string; mounts: { n: number } }> = {}) {
  const mounts = opts.mounts;
  const child = createRawSnippet(() => ({
    render: () => `<input data-testid="probe" />`,
    setup: () => {
      if (mounts) mounts.n++;
    },
  }));
  return render(AppShell, {
    version: opts.version ?? "1.2.3",
    children: child,
    footer: text("footer-extra"),
  });
}

beforeEach(() => {
  invoke.mockReset();
  invoke.mockResolvedValue(null);
});
afterEach(() => {
  cleanup();
  update.view = null;
  vi.useRealTimers();
});

describe("SPEC-028 breakpoints", () => {
  it("AC-028-01: layoutFor / isShort thresholds", () => {
    const got = [320, 639, 640, 899, 900, 1440].map(layoutFor);
    expect(got).toEqual(["narrow", "narrow", "medium", "medium", "wide", "wide"]);
    expect([373, 599, 600].map(isShort)).toEqual([true, true, false]);
    expect(BP).toEqual({ medium: 640, wide: 900, short: 600 });
  });

  it("AC-028-02: @media width/height queries only use the shared thresholds", () => {
    const files = [...walk(join(ROOT, "src"), (f) => f.endsWith(".svelte")), join(ROOT, "src", "app.css")];
    const allowed = new Set<number>([BP.medium, BP.wide, BP.short]);
    const offenders: string[] = [];
    for (const f of files) {
      const src = readFileSync(f, "utf8");
      for (const m of src.matchAll(/@media([^{]+)\{/g)) {
        const cond = m[1];
        if (!/\b(width|height)\b/.test(cond)) continue; // prefers-*, print, ...
        const found = [...cond.matchAll(/\(\s*(?:min|max)-(?:width|height)\s*:\s*([\d.]+)px\s*\)/g)];
        // Any width / height query we cannot read (range syntax, em / rem units) is an offender.
        const stripped = cond.replace(/\(\s*(?:min|max)-(?:width|height)\s*:\s*[\d.]+px\s*\)/g, "");
        if (/\b(width|height)\b/.test(stripped)) offenders.push(`${f}: unreadable ${cond.trim()}`);
        for (const c of found) {
          const n = Number(c[1]);
          // `max-*: N - 0.02px` mirrors `min-*: N` (no gap or overlap between tiers).
          const ok = allowed.has(n) || allowed.has(Math.round(n + 0.02));
          if (!ok) offenders.push(`${f}: ${c[0]}`);
        }
      }
    }
    expect(offenders).toEqual([]);
    expect(readFileSync(join(ROOT, "src/routes/welcome/+page.svelte"), "utf8")).not.toMatch(/560px/);
  });
});

describe("SPEC-028 shell", () => {
  it("AC-028-03: data-layout follows the viewport without remounting", async () => {
    installViewport(1000, 800);
    shell();
    const el = () => screen.getByTestId("app-shell");
    expect(el()).toHaveAttribute("data-layout", "wide");
    mockViewport(700);
    expect(el()).toHaveAttribute("data-layout", "medium");
    mockViewport(500);
    expect(el()).toHaveAttribute("data-layout", "narrow");
    mockViewport(1000);
    expect(el()).toHaveAttribute("data-layout", "wide");
  });

  it("AC-028-04: wide keeps the full sidebar", () => {
    installViewport(1000, 800);
    shell();
    const nav = screen.getByRole("navigation", { name: "Điều hướng chính" });
    for (const l of ["Dịch", "Từ điển", "Lịch sử", "Thư viện", "Cài đặt"]) {
      expect(nav).toHaveTextContent(l);
    }
    expect(screen.getByText("Dịch màn hình offline")).toBeInTheDocument();
    expect(screen.getByText("Xử lý ngay trên máy")).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "Giao diện" })).toBeInTheDocument();
    expect(screen.getByTestId("app-version")).toHaveTextContent("Phiên bản 1.2.3");
  });

  it("AC-028-05: medium is an icon rail with aria-labels", () => {
    installViewport(700, 800);
    shell();
    const nav = screen.getByRole("navigation", { name: "Điều hướng chính" });
    expect(nav).not.toHaveTextContent("Từ điển");
    for (const l of ["Dịch", "Từ điển", "Lịch sử", "Thư viện", "Cài đặt"]) {
      expect(screen.getByRole("link", { name: l })).toBeInTheDocument();
    }
    expect(screen.getByRole("link", { name: "Lịch sử" })).toHaveAttribute("aria-current", "page");
    expect(screen.queryByText(/FlashTrans/, { selector: ".wordmark" })).toBeNull();
    const buttons = screen.getByRole("group", { name: "Giao diện" }).querySelectorAll("button");
    expect(buttons).toHaveLength(3);
    for (const b of buttons) expect(b).toHaveAttribute("aria-pressed");
  });

  it("AC-028-06: rail tooltip after 400ms on hover, at once on focus, hidden on Esc / leave", async () => {
    vi.useFakeTimers();
    installViewport(700, 800);
    shell();
    const link = screen.getByRole("link", { name: "Từ điển" });
    await fireEvent.mouseEnter(link.parentElement!);
    vi.advanceTimersByTime(350);
    expect(screen.queryByRole("tooltip")).toBeNull();
    vi.advanceTimersByTime(100);
    flushSync();
    const tip = screen.getByRole("tooltip");
    expect(tip).toHaveTextContent("Từ điển");
    expect(link).toHaveAttribute("aria-describedby", tip.id);
    await fireEvent.mouseLeave(link.parentElement!);
    expect(screen.queryByRole("tooltip")).toBeNull();

    await fireEvent.focusIn(link);
    expect(screen.getByRole("tooltip")).toHaveTextContent("Từ điển");
    await fireEvent.keyDown(link, { key: "Escape" });
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  it("AC-028-07: footer collapses to a dot with tooltip and an icon version button", async () => {
    installViewport(700, 800);
    const onversionclick = vi.fn();
    render(AppShell, { version: "1.2.3", children: text("x"), onversionclick });
    expect(screen.queryByText("Xử lý ngay trên máy")).toBeNull();
    const dot = screen.getByRole("button", {
      name: "Xử lý ngay trên máy — nội dung màn hình không rời khỏi máy",
    });
    await fireEvent.focusIn(dot);
    expect(screen.getByRole("tooltip")).toHaveTextContent("Xử lý ngay trên máy — nội dung màn hình");
    const ver = screen.getByRole("button", { name: "Phiên bản 1.2.3" });
    expect(screen.queryByTestId("update-dot")).toBeNull();
    await fireEvent.click(ver);
    expect(onversionclick).toHaveBeenCalledTimes(1);
  });

  it("AC-028-07: an available update puts a dot and the new version on the icon", async () => {
    installViewport(700, 800);
    update.view = { ...UPDATE_VIEW, status: "available", latest: "2.0.0", dismissed: true };
    const onversionclick = vi.fn();
    render(AppShell, { version: "1.2.3", children: text("x"), onversionclick });
    expect(screen.getByTestId("update-dot")).toBeInTheDocument();
    const ver = screen.getByRole("button", { name: "Phiên bản 1.2.3 — có bản 2.0.0" });
    await fireEvent.click(ver);
    expect(onversionclick).toHaveBeenCalledTimes(1);
    update.view = { ...UPDATE_VIEW, status: "required", latest: "3.0.0" };
    flushSync();
    expect(screen.getByRole("button", { name: "Phiên bản 1.2.3 — có bản 3.0.0" })).toBeInTheDocument();
  });

  it("AC-028-08: narrow shows top bar and a bottom nav with 5 items", () => {
    installViewport(500, 800);
    shell();
    expect(screen.getByText("Thêm")).toHaveAttribute("aria-haspopup", "dialog");
    expect(screen.getByText("Thêm").closest("button")).toHaveAttribute("aria-expanded", "false");
    const nav = screen.getByRole("navigation", { name: "Điều hướng chính" });
    expect(nav.querySelectorAll("a")).toHaveLength(5);
    expect(nav.querySelector('a[aria-current="page"]')).toHaveAttribute("aria-label", "Lịch sử");
    expect(document.querySelector("aside")).toBeNull();
  });

  it("AC-028-09: the More panel is a labelled dialog with the shell extras and focus rules", async () => {
    installViewport(500, 800);
    render(AppShell, {
      version: "1.2.3",
      children: createRawSnippet(() => ({
        render: () => `<div><button data-testid="other">other</button></div>`,
      })),
      footer: text("footer-extra"),
    });
    const more = screen.getByRole("button", { name: /Thêm/ });
    expect(more).toHaveAttribute("aria-haspopup", "dialog");
    await fireEvent.click(more);
    expect(more).toHaveAttribute("aria-expanded", "true");
    const panel = screen.getByRole("dialog", { name: "Thêm" });
    expect(panel).toHaveTextContent("Xử lý ngay trên máy");
    expect(panel).toHaveTextContent("Phiên bản 1.2.3");
    expect(panel).toHaveTextContent("footer-extra");
    expect(panel.querySelector('[role="group"]')).not.toBeNull();
    expect(panel.querySelector('[role="menu"]')).toBeNull();
    // focus moves to the first focusable element inside
    await vi.waitFor(() => expect(panel.contains(document.activeElement)).toBe(true));

    // Esc -> closes, focus back on "Thêm"
    await fireEvent.keyDown(window, { key: "Escape" });
    await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "Thêm" })).toBeNull());
    expect(more).toHaveAttribute("aria-expanded", "false");
    await vi.waitFor(() => expect(more).toHaveFocus());

    // click on a dead area -> closes, focus back on "Thêm"
    await fireEvent.click(more);
    await vi.waitFor(() => expect(screen.getByRole("dialog", { name: "Thêm" })).toBeInTheDocument());
    (document.activeElement as HTMLElement).blur();
    await fireEvent.pointerDown(document.body);
    await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "Thêm" })).toBeNull());
    await vi.waitFor(() => expect(more).toHaveFocus());

    // click on another focusable element -> closes, focus is on that element
    await fireEvent.click(more);
    await vi.waitFor(() => expect(screen.getByRole("dialog", { name: "Thêm" })).toBeInTheDocument());
    const other = screen.getByTestId("other");
    await fireEvent.pointerDown(other);
    other.focus();
    await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "Thêm" })).toBeNull());
    expect(other).toHaveFocus();

    // Tab out of the panel -> closes, focus stays on the new element
    await fireEvent.click(more);
    await vi.waitFor(() => expect(screen.getByRole("dialog", { name: "Thêm" })).toBeInTheDocument());
    other.focus();
    await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "Thêm" })).toBeNull());
    expect(other).toHaveFocus();
    expect(more).toHaveAttribute("aria-expanded", "false");
  });

  it("AC-028-12: crossing breakpoints keeps the page instance and its input value", async () => {
    installViewport(1000, 800);
    const mounts = { n: 0 };
    shell({ mounts });
    const input = screen.getByTestId("probe") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "context text" } });
    mockViewport(500);
    mockViewport(1000);
    mockViewport(700);
    expect(mounts.n).toBe(1);
    expect(screen.getByTestId("probe")).toBe(input);
    expect((screen.getByTestId("probe") as HTMLInputElement).value).toBe("context text");
    expect(invoke).not.toHaveBeenCalledWith("pipeline_connect");
  });

  it("AC-028-13: short height hides the sidebar sub-lines", () => {
    installViewport(1000, 500);
    shell();
    expect(screen.getByTestId("app-shell")).toHaveAttribute("data-short", "true");
    const css = readFileSync(join(ROOT, "src/lib/components/AppShell.svelte"), "utf8");
    expect(css).toMatch(/data-short="true"\][^{]*\.brand-sub/);
    expect(css).toMatch(/overflow-y:\s*auto/);
  });
});

describe("SPEC-028 window size", () => {
  it("AC-028-14: main window min size is 480x560, default 960x640", () => {
    const conf = JSON.parse(readFileSync(join(ROOT, "src-tauri/tauri.conf.json"), "utf8"));
    const main = conf.app.windows.find((w: { label: string }) => w.label === "main");
    expect(main).toMatchObject({ minWidth: 480, minHeight: 560, width: 960, height: 640 });
  });

  it("AC-028-15: manual checklist exists", () => {
    expect(existsSync(join(ROOT, "tests/manual/SPEC-028-responsive.md"))).toBe(true);
    const md = readFileSync(join(ROOT, "tests/manual/SPEC-028-responsive.md"), "utf8");
    for (const ac of ["AC-028-15", "AC-028-39", "AC-028-40"]) expect(md).toContain(ac);
  });
});

describe("SPEC-028 identifier labels", () => {
  const model = (name: string) => ({
    id: "m",
    name,
    kind: "translate" as const,
    runtime: "llama.cpp",
    languages: ["vi"],
    size_bytes: 1,
    ram_required_mb: 2000,
    license: "MIT",
    commercial_use: true,
    description: "",
    fit: "ok" as const,
    status: "active" as const,
    replaced_by: null,
    state: { status: "not_installed" as const },
    state_version: 1,
    active: false,
  });

  it("AC-028-35: a 120-char model name is a one-line label whose title has the full text", () => {
    const name = "M".repeat(120);
    render(ModelCard, { model: model(name) as never, onaction: () => {} });
    const el = screen.getByTitle(name);
    expect(el).toHaveClass("truncate-id");
    expect(el).toHaveTextContent(name);
  });

  it("AC-028-35: pinned region names carry a title and the shared truncation class", () => {
    const css = readFileSync(join(ROOT, "src/lib/components/PinnedRegions.svelte"), "utf8");
    expect(css).toMatch(/class="nm" title=\{p\.name\}/);
    expect(css).toMatch(/\.nm\s*\{[^}]*text-overflow:\s*ellipsis/);
    void PinnedRegions;
  });

  it("AC-028-35: .truncate-id utility is a single-line ellipsis", () => {
    const css = readFileSync(join(ROOT, "src/app.css"), "utf8");
    expect(css).toMatch(/\.truncate-id\s*\{[^}]*text-overflow:\s*ellipsis[^}]*white-space:\s*nowrap/s);
    expect(css).toMatch(/overflow-wrap:\s*anywhere/);
  });
});
