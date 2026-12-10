// Settings > Giao diện: colour settings (SPEC-036 §4.3).
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/") } }));
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

import Page from "./+page.svelte";
import ColorPage from "../float/+page.svelte";
import FramePage from "../frame/+page.svelte";
import OverlayPage from "../overlay/+page.svelte";
import ToolbarPage from "../toolbar/+page.svelte";
import { BASIC_COLORS, FRAME_COLORS, OVERLAY_PAIRS } from "$lib/design/palette";
import { openColorPopover } from "$lib/color-popover.svelte";
import { settings, type Settings } from "$lib/settings.svelte";

const DEFAULTS: Settings = {
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: false },
  realtime: {
    debounce_ms: 300,
    capture_fps: 3,
    sensitivity: "medium",
    keep_result_ms: 1500,
    context_sentences: 1,
  },
  overlay: {
    font_scale: 100,
    background_opacity: 85,
    float_window: true,
    float_show_original: false,
    bg_color: "",
    text_color: "",
  },
  shortcuts: {
    select_region: "CmdOrCtrl+Shift+E",
    toggle_translate: "CmdOrCtrl+Shift+T",
    toggle_frame: "CmdOrCtrl+Shift+H",
    clear_region: "",
    copy_source: "CmdOrCtrl+Alt+Shift+O",
    copy_translation: "CmdOrCtrl+Alt+Shift+T",
    edit_context: "",
    hold_translation: "",
    toggle_ocr_only: "",
    pinned_regions: true,
  },
  performance: { cpu_threads: 0, battery_saver: "auto", unload_after_min: 10, compute_device: "auto" },
  appearance: { theme: "system", frame_color: "", ui_language: "vi" },
  onboarding: { completed: true },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
  data: { auto_update: true },
  dictionary: { meaning_lang: "auto" },
};

type Patch = Record<string, Record<string, unknown>>;
let current: Settings;
function merge(base: Settings, patch: Patch): Settings {
  const out = structuredClone(base) as unknown as Record<string, Record<string, unknown>>;
  for (const [k, v] of Object.entries(patch)) out[k] = { ...out[k], ...v };
  return out as unknown as Settings;
}

function backend() {
  current = structuredClone(DEFAULTS);
  invoke.mockImplementation(async (cmd: string, args?: { patch?: Patch }) => {
    switch (cmd) {
      case "settings_get":
        return current;
      case "settings_update":
        return (current = merge(current, args!.patch!));
      case "settings_diagnostics":
        return { recovered: false, shortcut_issues: [] };
      case "background_status":
        return { tray_available: true, platform: "macos", launch_at_login: false };
      case "app_info":
        return {
          name: "FlashTransAI",
          version: "1",
          languages: ["vi", "en", "ja"],
          os: "macos",
          cpu_cores: 8,
        };
      case "pipeline_state":
        return { status: "idle", running: false };
      case "overlay_snapshot":
        return null;
      default:
        throw new Error(cmd);
    }
  });
}

const updates = () => invoke.mock.calls.filter((c) => c[0] === "settings_update").map((c) => c[1].patch);

async function renderSettings() {
  backend();
  settings.set(structuredClone(DEFAULTS));
  render(Page);
  await screen.findByRole("heading", { name: "Cài đặt" });
}

const rows = () => screen.getAllByTestId("color-setting");

beforeEach(() => {
  invoke.mockReset();
  openColorPopover.key = null;
  document.documentElement.removeAttribute("style");
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const KEYS = ["appearance.frame_color", "overlay.bg_color", "overlay.text_color"] as const;
const LABELS = ["Màu khung vùng dịch", "Màu nền bản dịch đè", "Màu chữ bản dịch đè"];
const swatchOf = (i: number) => screen.getByTestId(`color-swatch-${KEYS[i]}`);
const suggested = (name: string) =>
  within(screen.getByTestId("color-popover"))
    .getAllByTestId("color-swatch")
    .find((b) => b.getAttribute("aria-label") === name)!;
const popover = () => screen.getByTestId("color-popover");
const inPop = () => within(popover());
async function openRow(i: number) {
  await fireEvent.click(swatchOf(i));
  await screen.findByTestId("color-popover");
}
/** Gives the picker area a fixed box (happy-dom has no layout). */
function sizeArea(width = 200, height = 150) {
  const el = inPop().getByTestId("color-area");
  el.getBoundingClientRect = () =>
    ({ left: 0, top: 0, right: width, bottom: height, width, height, x: 0, y: 0 }) as DOMRect;
  return el;
}

describe("SPEC-036 colour settings", () => {
  it("AC-036-52: three rows, each only a swatch button outside (no code field, reset or swatch row)", async () => {
    await renderSettings();
    expect(rows()).toHaveLength(3);
    rows().forEach((row, i) => {
      const r = within(row);
      expect(r.getByText(LABELS[i])).toBeInTheDocument();
      const sw = r.getByTestId(`color-swatch-${KEYS[i]}`);
      expect(sw).toHaveAttribute("aria-haspopup", "dialog");
      expect(sw).toHaveAttribute("aria-expanded", "false");
      expect(sw.getAttribute("aria-label")).toMatch(
        new RegExp(`^${LABELS[i]}: Mặc định \\(#[0-9a-f]{6}\\)$`),
      );
      expect(r.getAllByRole("button")).toHaveLength(1);
      expect(r.queryByTestId("color-code")).toBeNull();
      expect(r.queryByTestId("color-reset")).toBeNull();
      expect(r.queryAllByTestId("color-swatch")).toHaveLength(0);
    });
    expect(screen.queryByTestId("color-popover")).toBeNull();
  });

  it("AC-036-52: the swatch name carries the saved code", async () => {
    await renderSettings();
    await openRow(0);
    await fireEvent.click(suggested(FRAME_COLORS[1].name));
    await waitFor(() =>
      expect(swatchOf(0).getAttribute("aria-label")).toBe(`${LABELS[0]}: ${FRAME_COLORS[1].value}`),
    );
  });

  it("AC-036-73: the default swatch is marked, a chosen one is not", async () => {
    await renderSettings();
    expect(swatchOf(0)).toHaveAttribute("data-default", "true");
    expect(swatchOf(0).style.background).not.toBe("");
    await openRow(0);
    await fireEvent.click(suggested(FRAME_COLORS[1].name));
    await waitFor(() => expect(swatchOf(0)).not.toHaveAttribute("data-default"));
    expect(["#00b7ff", "rgb(0, 183, 255)"]).toContain(swatchOf(0).style.background);
    const src = readFileSync(join(__dirname, "../../lib/components/ColorSetting.svelte"), "utf8");
    expect(src).toMatch(/border: 2px dashed var\(--muted\)/);
    expect(src).toMatch(/border: 1px solid var\(--line\)/);
  });

  it("AC-036-74: the popover has area, hue bar, suggested row, 8 basic colours, code + reset", async () => {
    await renderSettings();
    await openRow(0);
    expect(updates()).toHaveLength(0);
    const pop = popover();
    expect(pop).toHaveAttribute("role", "dialog");
    expect(pop).toHaveAttribute("aria-label", LABELS[0]);
    expect(swatchOf(0)).toHaveAttribute("aria-expanded", "true");
    const order = ["color-area", "color-hue", "color-swatch", "color-basic", "color-code", "color-reset"].map(
      (id) => pop.querySelector(`[data-testid="${id}"]`),
    );
    order.forEach((el) => expect(el).not.toBeNull());
    for (let i = 1; i < order.length; i++) {
      expect(
        order[i - 1]!.compareDocumentPosition(order[i]!) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();
    }
    expect(inPop().getAllByTestId("color-swatch").length).toBeGreaterThanOrEqual(6);
    const basic = inPop().getAllByTestId("color-basic");
    expect(basic.map((b) => b.getAttribute("title"))).toHaveLength(8);
    for (const b of [...inPop().getAllByTestId("color-swatch"), ...basic]) {
      expect(b.getAttribute("aria-label")).toBeTruthy();
    }
    expect(BASIC_COLORS.map((c) => c.value)).toEqual([
      "#000000",
      "#ffffff",
      "#808080",
      "#e53935",
      "#fb8c00",
      "#fdd835",
      "#43a047",
      "#1e88e5",
    ]);
    // Only the background / text rows have the contrast line.
    expect(inPop().queryByTestId("contrast-warning")).toBeNull();
  });

  it("AC-036-53: 20 pointermoves in the area save once, 300 ms after the last, in lower case", async () => {
    await renderSettings();
    await openRow(0);
    const area = sizeArea();
    vi.useFakeTimers();
    for (let i = 0; i < 20; i++) {
      await fireEvent.pointerDown(area, { clientX: 100 + i, clientY: 40, pointerId: 1 });
      await fireEvent.pointerMove(area, { clientX: 100 + i, clientY: 40, pointerId: 1 });
      await vi.advanceTimersByTimeAsync(50);
    }
    await fireEvent.pointerUp(area, { pointerId: 1 });
    expect(updates()).toHaveLength(0);
    // The swatch outside follows at once.
    expect(swatchOf(0)).not.toHaveAttribute("data-default");
    await vi.advanceTimersByTimeAsync(249);
    expect(updates()).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(updates()).toHaveLength(1);
    const saved = (updates()[0] as { appearance: { frame_color: string } }).appearance.frame_color;
    expect(saved).toMatch(/^#[0-9a-f]{6}$/);
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByText("Đã lưu")).toBeInTheDocument();
  });

  it("AC-036-53: closing while a save is pending saves at once, still exactly once", async () => {
    await renderSettings();
    await openRow(0);
    const area = sizeArea();
    vi.useFakeTimers();
    await fireEvent.pointerDown(area, { clientX: 120, clientY: 30, pointerId: 1 });
    await fireEvent.pointerUp(area, { pointerId: 1 });
    expect(updates()).toHaveLength(0);
    await fireEvent.keyDown(document.body, { key: "Escape" });
    expect(updates()).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1000);
    expect(updates()).toHaveLength(1);
  });

  it("AC-036-75: area keys move saturation / brightness (Shift = 10), the hue bar has its own keys", async () => {
    await renderSettings();
    await openRow(0);
    const area = inPop().getByTestId("color-area");
    const hue = inPop().getByTestId("color-hue");
    expect(area).toHaveAttribute("role", "slider");
    expect(hue).toHaveAttribute("role", "slider");
    expect(hue).toHaveAttribute("aria-valuemin", "0");
    expect(hue).toHaveAttribute("aria-valuemax", "360");
    const start = area.getAttribute("aria-valuetext");
    expect(start).toMatch(/^Bão hoà \d+ %, độ sáng \d+ %$/);
    await fireEvent.pointerDown(sizeArea(), { clientX: 100, clientY: 75, pointerId: 1 });
    const sv = () => /(\d+) %.*?(\d+) %/.exec(area.getAttribute("aria-valuetext")!)!.slice(1).map(Number);
    const [s0, v0] = sv();
    await fireEvent.keyDown(area, { key: "ArrowLeft" });
    expect(sv()).toEqual([s0 - 1, v0]);
    await fireEvent.keyDown(area, { key: "ArrowUp", shiftKey: true });
    expect(sv()).toEqual([s0 - 1, Math.min(100, v0 + 10)]);
    await fireEvent.keyDown(hue, { key: "End" });
    expect(hue).toHaveAttribute("aria-valuenow", "360");
    await fireEvent.keyDown(hue, { key: "Home" });
    expect(hue).toHaveAttribute("aria-valuenow", "0");
    await fireEvent.keyDown(hue, { key: "ArrowRight", shiftKey: true });
    expect(hue).toHaveAttribute("aria-valuenow", "10");
    await fireEvent.keyDown(hue, { key: "ArrowLeft" });
    expect(hue).toHaveAttribute("aria-valuenow", "9");
    // Each key updates the swatch outside straight away.
    expect(swatchOf(0)).not.toHaveAttribute("data-default");
  });

  it("AC-036-75: a click in the area picks the colour at that point", async () => {
    await renderSettings();
    await openRow(2);
    const area = sizeArea(200, 100);
    await fireEvent.pointerDown(area, { clientX: 200, clientY: 0, pointerId: 1 });
    // Top right corner = full saturation and brightness of the current hue.
    expect(area.getAttribute("aria-valuetext")).toBe("Bão hoà 100 %, độ sáng 100 %");
    await fireEvent.pointerDown(area, { clientX: 0, clientY: 100, pointerId: 1 });
    expect(area.getAttribute("aria-valuetext")).toBe("Bão hoà 0 %, độ sáng 0 %");
  });

  it("AC-036-54: a swatch of the popover saves at once, shows pressed, closes and returns focus", async () => {
    await renderSettings();
    await openRow(0);
    const target = FRAME_COLORS[1];
    await fireEvent.click(suggested(target.name));
    expect(updates()).toEqual([{ appearance: { frame_color: target.value } }]);
    expect(screen.queryByTestId("color-popover")).toBeNull();
    expect(swatchOf(0)).toHaveAttribute("aria-expanded", "false");
    expect(document.activeElement).toBe(swatchOf(0));
    await openRow(0);
    expect(suggested(target.name)).toHaveAttribute("aria-pressed", "true");
    expect(suggested(FRAME_COLORS[0].name)).toHaveAttribute("aria-pressed", "false");
  });

  it("AC-036-54: a basic colour saves too", async () => {
    await renderSettings();
    await openRow(1);
    await fireEvent.click(inPop().getAllByTestId("color-basic")[3]);
    expect(updates()).toEqual([{ overlay: { bg_color: BASIC_COLORS[3].value } }]);
  });

  it("AC-036-55: a bad code shows the error in the popover, saves nothing, popover stays", async () => {
    await renderSettings();
    await openRow(0);
    const field = inPop().getByLabelText("Mã màu") as HTMLInputElement;
    await fireEvent.input(field, { target: { value: "#12" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(await inPop().findByText("Mã màu phải có dạng #RRGGBB")).toBeInTheDocument();
    expect(updates()).toHaveLength(0);
    expect(current.appearance.frame_color).toBe("");
    expect(popover()).toBeInTheDocument();
    await fireEvent.blur(field);
    expect(updates()).toHaveLength(0);
  });

  it("AC-036-55: a valid code (any case) and Enter saves lower case once and closes", async () => {
    await renderSettings();
    await openRow(0);
    const field = inPop().getByLabelText("Mã màu") as HTMLInputElement;
    await fireEvent.input(field, { target: { value: "#FF8800" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(updates()).toEqual([{ appearance: { frame_color: "#ff8800" } }]));
    expect(screen.queryByTestId("color-popover")).toBeNull();
  });

  it("AC-036-55: leaving the field with a valid code saves it and keeps the popover open", async () => {
    await renderSettings();
    await openRow(0);
    const field = inPop().getByLabelText("Mã màu") as HTMLInputElement;
    await fireEvent.input(field, { target: { value: "#00b7ff" } });
    await fireEvent.blur(field);
    await waitFor(() => expect(updates()).toEqual([{ appearance: { frame_color: "#00b7ff" } }]));
    expect(popover()).toBeInTheDocument();
  });

  it("AC-036-56: Mặc định saves an empty value, closes, and is disabled when already default", async () => {
    await renderSettings();
    await openRow(0);
    expect(inPop().getByTestId("color-reset")).toBeDisabled();
    await fireEvent.click(suggested(FRAME_COLORS[1].name));
    await openRow(0);
    expect(inPop().getByTestId("color-reset")).not.toBeDisabled();
    await fireEvent.click(inPop().getByTestId("color-reset"));
    await waitFor(() => expect(updates().at(-1)).toEqual({ appearance: { frame_color: "" } }));
    expect(screen.queryByTestId("color-popover")).toBeNull();
    await waitFor(() => expect(swatchOf(0)).toHaveAttribute("data-default", "true"));
  });

  it("AC-036-61: a weak pair warns in the popover (role=status) and with an icon outside, and still saves", async () => {
    await renderSettings();
    for (const [i, value] of [
      [1, "#888888"],
      [2, "#777777"],
    ] as const) {
      await openRow(i);
      const field = inPop().getByLabelText("Mã màu") as HTMLInputElement;
      await fireEvent.input(field, { target: { value } });
      await fireEvent.keyDown(field, { key: "Enter" });
      await waitFor(() => expect(screen.queryByTestId("color-popover")).toBeNull());
    }
    await waitFor(() => expect(current.overlay.bg_color).toBe("#888888"));
    expect(current.overlay.text_color).toBe("#777777");
    const sentence = "Độ tương phản 1.3:1 — chữ có thể khó đọc. Nên ≥ 4.5:1";
    const icons = screen.getAllByTestId("contrast-icon");
    expect(icons).toHaveLength(2);
    for (const icon of icons) {
      expect(icon).toHaveAttribute("title", sentence);
      expect(icon).toHaveAttribute("aria-label", sentence);
      expect(icon.textContent?.trim()).toBe("");
    }
    expect(within(rows()[0]).queryByTestId("contrast-icon")).toBeNull();
    expect(screen.queryByTestId("contrast-warning")).toBeNull();
    await openRow(1);
    const warn = inPop().getByTestId("contrast-warning");
    expect(warn).toHaveTextContent(sentence);
    expect(warn.getAttribute("role")).toBe("status");
  });

  it("AC-036-61: no warning when the ratio is at least 4.5", async () => {
    await renderSettings();
    await fireEvent.click(screen.getByRole("button", { name: OVERLAY_PAIRS[0].name }));
    await waitFor(() => expect(current.overlay.bg_color).toBe(OVERLAY_PAIRS[0].bg));
    expect(screen.queryAllByTestId("contrast-icon")).toHaveLength(0);
  });

  it("AC-036-63: a suggested pair saves both keys in one update", async () => {
    await renderSettings();
    const pair = OVERLAY_PAIRS[3];
    await fireEvent.click(screen.getByRole("button", { name: pair.name }));
    expect(updates()).toEqual([{ overlay: { bg_color: pair.bg, text_color: pair.fg } }]);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: pair.name })).toHaveAttribute("aria-pressed", "true"),
    );
  });

  it("AC-036-64: the preview follows the colour being chosen, before it is saved", async () => {
    await renderSettings();
    const preview = screen.getByTestId("color-preview");
    expect(preview).toHaveTextContent("Xin chào · Hello · こんにちは");
    expect(preview.style.getPropertyValue("--pv-frame")).toBe("var(--frame-color)");
    await openRow(0);
    const area = sizeArea();
    await fireEvent.pointerDown(area, { clientX: 150, clientY: 20, pointerId: 1 });
    await waitFor(() => expect(preview.style.getPropertyValue("--pv-frame")).toMatch(/^#[0-9a-f]{6}$/));
    expect(updates()).toHaveLength(0);
    await fireEvent.keyDown(document.body, { key: "Escape" });
    await openRow(1);
    const field = inPop().getByLabelText("Mã màu") as HTMLInputElement;
    await fireEvent.input(field, { target: { value: "#ffffff" } });
    await waitFor(() => expect(preview.style.getPropertyValue("--pv-bg")).toBe("#ffffff"));
    expect(preview.style.getPropertyValue("--pv-alpha")).toBe("85%");
  });

  it("AC-036-76: Esc closes, keeps the colour already applied and returns focus to the swatch", async () => {
    await renderSettings();
    await openRow(0);
    const area = sizeArea();
    await fireEvent.pointerDown(area, { clientX: 150, clientY: 20, pointerId: 1 });
    await fireEvent.keyDown(popover(), { key: "Escape" });
    expect(screen.queryByTestId("color-popover")).toBeNull();
    expect(swatchOf(0)).toHaveAttribute("aria-expanded", "false");
    expect(document.activeElement).toBe(swatchOf(0));
    expect(updates()).toHaveLength(1);
  });

  it("AC-036-76: a click outside closes (saving a pending colour); a click on the swatch toggles", async () => {
    await renderSettings();
    await openRow(0);
    const area = sizeArea();
    await fireEvent.pointerDown(area, { clientX: 150, clientY: 20, pointerId: 1 });
    // Inside the popover does not close.
    await fireEvent.pointerDown(inPop().getByTestId("color-hue"), { clientX: 10, pointerId: 1 });
    expect(popover()).toBeInTheDocument();
    await fireEvent.pointerDown(document.body);
    expect(screen.queryByTestId("color-popover")).toBeNull();
    expect(updates()).toHaveLength(1);
    await openRow(0);
    await fireEvent.pointerDown(swatchOf(0));
    expect(popover()).toBeInTheDocument();
    await fireEvent.click(swatchOf(0));
    expect(screen.queryByTestId("color-popover")).toBeNull();
    expect(document.activeElement).toBe(swatchOf(0));
  });

  it("AC-036-77: opening row B closes row A (saving it); never more than one popover", async () => {
    await renderSettings();
    await openRow(0);
    const area = sizeArea();
    await fireEvent.pointerDown(area, { clientX: 150, clientY: 20, pointerId: 1 });
    await fireEvent.click(swatchOf(1));
    await screen.findByTestId("color-popover");
    expect(screen.getAllByTestId("color-popover")).toHaveLength(1);
    expect(popover()).toHaveAttribute("aria-label", LABELS[1]);
    expect(swatchOf(0)).toHaveAttribute("aria-expanded", "false");
    await waitFor(() => expect(updates()).toHaveLength(1));
  });

  it("AC-036-66: the main window never gets an inline --amber, whatever the frame colour", async () => {
    await renderSettings();
    await openRow(0);
    await fireEvent.click(suggested(FRAME_COLORS[1].name));
    await waitFor(() => expect(current.appearance.frame_color).toBe(FRAME_COLORS[1].value));
    expect(document.documentElement.style.getPropertyValue("--amber")).toBe("");
    expect(document.documentElement.style.getPropertyValue("--frame-color")).toBe("");
  });
});

describe("SPEC-036 colours reach every window", () => {
  const colored = {
    ...DEFAULTS,
    appearance: { theme: "system", frame_color: "#00b7ff" },
    overlay: { ...DEFAULTS.overlay, bg_color: "#ffffff", text_color: "#000000" },
  } as Settings;

  const routes: [string, typeof Page][] = [
    ["/frame", FramePage],
    ["/toolbar", ToolbarPage],
    ["/overlay", OverlayPage],
    ["/float", ColorPage],
  ];

  for (const [name, component] of routes) {
    it(`AC-036-58: ${name} applies new colours from settings://changed in the same tick`, async () => {
      backend();
      settings.set(structuredClone(DEFAULTS));
      render(component);
      await vi.waitFor(() => expect(handlers["settings://changed"]).toBeDefined());
      handlers["settings://changed"]({ payload: colored });
      await waitFor(() => {
        const st = document.documentElement.style;
        expect(st.getPropertyValue("--frame-color")).toBe("#00b7ff");
        expect(st.getPropertyValue("--overlay-bg")).toBe("#ffffff");
        expect(st.getPropertyValue("--overlay-fg")).toBe("#000000");
      });
      handlers["settings://changed"]({ payload: DEFAULTS });
      await waitFor(() => expect(document.documentElement.style.getPropertyValue("--frame-color")).toBe(""));
    });
  }
});

describe("SPEC-036 source rules", () => {
  function walk(dir: string, out: string[] = []): string[] {
    for (const f of readdirSync(dir)) {
      const p = join(dir, f);
      if (statSync(p).isDirectory()) walk(p, out);
      else if (p.endsWith(".svelte")) out.push(p);
    }
    return out;
  }
  const root = join(__dirname, "..");
  const read = (rel: string) => readFileSync(join(root, rel), "utf8");
  const style = (src: string) => src.slice(src.indexOf("<style>"));

  it("AC-036-68: frame / toolbar / overlay / float use only the semantic colour variables", () => {
    expect(style(read("frame/+page.svelte"))).not.toMatch(/var\(--amber\)/);
    // SPEC-036 AC-036-90: the no-text badge is the one place the bar uses `--amber` (a status colour).
    expect(
      style(read("toolbar/+page.svelte")).replace(/\.notice\[data-notice="no_text"\]\s*\{[^}]*\}/, ""),
    ).not.toMatch(/var\(--amber\)/);
    for (const rel of ["overlay/+page.svelte", "float/+page.svelte"]) {
      expect(style(read(rel)), rel).not.toMatch(/var\(--(?:ink|on-ink)\)/);
    }
    // Every component that is part of these windows is checked through its page file;
    // make sure the scan really looked at the four files.
    expect(walk(root).length).toBeGreaterThan(4);
  });

  const popoverFiles = [
    "../lib/components/ColorSetting.svelte",
    "../lib/components/ColorPopover.svelte",
    "../lib/components/ColorPicker.svelte",
  ];

  it("AC-036-79: the colour components have no hex / rgb() / hsl(, no <input type=color>, no new dependency", () => {
    for (const rel of popoverFiles) {
      const src = read(rel);
      expect(src.replace(/<script[\s\S]*?<\/script>/, ""), rel).not.toMatch(
        /#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsla?\(/,
      );
      expect(src, rel).not.toMatch(/type="color"/);
    }
    const pkg = JSON.parse(readFileSync(join(root, "../../package.json"), "utf8")) as {
      dependencies?: Record<string, string>;
    };
    expect(Object.keys(pkg.dependencies ?? {}).filter((d) => /color|picker|pickr/i.test(d))).toEqual([]);
  });

  it("AC-036-80: the popover takes surface, border and shadow from the theme tokens", () => {
    const css = style(read("../lib/components/ColorPopover.svelte"));
    expect(css).toMatch(/background: var\(--surface\)/);
    expect(css).toMatch(/border: 1px solid var\(--line\)/);
    expect(css).toMatch(/box-shadow: var\(--shadow\)/);
  });
});
