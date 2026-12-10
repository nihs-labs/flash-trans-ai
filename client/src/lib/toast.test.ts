// SPEC-025: toast store + Toaster component.
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const handlers = vi.hoisted(() => ({}) as Record<string, (e: { payload: unknown }) => void>);
const listenStats = vi.hoisted(() => ({ calls: 0, active: 0 }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    listenStats.calls++;
    listenStats.active++;
    return Promise.resolve(() => {
      listenStats.active--;
      delete handlers[name];
    });
  },
}));

import Toaster from "$lib/components/Toaster.svelte";
import { toast, TOAST_EVENT } from "$lib/toast.svelte";
import { toastMessage } from "$lib/errors";
import { setLocale } from "$lib/i18n/index.svelte";

const SRC = join(__dirname);
const toasts = () => screen.queryAllByTestId("toast");
const texts = () => toasts().map((t) => t.querySelector(".msg")?.textContent);

async function mount() {
  const r = render(Toaster);
  await tick();
  return r;
}

async function advance(ms: number) {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
}

beforeEach(() => {
  vi.useFakeTimers();
  toast.reset();
});
afterEach(() => {
  toast.reset();
  vi.useRealTimers();
});

describe("Toaster (SPEC-025)", () => {
  it("AC-025-01: toast appears in the bottom-right toaster, 16px from the edges, max 360px", async () => {
    await mount();
    expect(screen.getByTestId("toaster")).toHaveAttribute("data-position", "bottom-right");
    toast.error("Lỗi");
    await tick();
    expect(within(screen.getByTestId("toaster")).getAllByTestId("toast")).toHaveLength(1);
    const css = readFileSync(join(SRC, "components/Toaster.svelte"), "utf8");
    expect(css).toMatch(/right:\s*16px/);
    expect(css).toMatch(/bottom:\s*16px/);
    expect(readFileSync(join(SRC, "components/Toast.svelte"), "utf8")).toMatch(/max-width:\s*min\(360px/);
  });

  it("AC-025-02: each kind has its class and icon; colours come from tokens only", async () => {
    await mount();
    for (const [k, cls] of [
      ["error", "toast-error"],
      ["warn", "toast-warn"],
      ["success", "toast-success"],
      ["info", "toast-info"],
    ] as const) {
      toast.reset();
      toast[k](k);
      await tick();
      expect(toasts()[0]).toHaveClass(cls);
    }
    toast.reset();
    for (const k of ["error", "warn", "success"] as const) toast[k](k);
    await tick();
    const icons = toasts().map((t) => t.querySelector("[data-icon]")?.getAttribute("data-icon"));
    expect(icons).toEqual(["alert", "alert", "check"]);
    toast.reset();
    toast.info("i");
    await tick();
    expect(toasts()[0].querySelector("[data-icon]")).toHaveAttribute("data-icon", "info");
    for (const f of ["Toast.svelte", "Toaster.svelte"]) {
      const src = readFileSync(join(SRC, "components", f), "utf8");
      expect(src).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    }
    const toastSrc = readFileSync(join(SRC, "components/Toast.svelte"), "utf8");
    for (const v of ["--rose", "--amber", "--teal", "--surface", "--ink"]) expect(toastSrc).toContain(v);
  });

  it("AC-025-03: success / info hide after 4000 ms, warn after 6000 ms", async () => {
    await mount();
    toast.success("s");
    toast.info("i");
    toast.warn("w");
    await tick();
    await advance(3999);
    expect(toasts()).toHaveLength(3);
    await advance(1);
    expect(texts()).toEqual(["w"]);
    await advance(1999);
    expect(toasts()).toHaveLength(1);
    await advance(1);
    expect(toasts()).toHaveLength(0);
  });

  it("AC-025-04: error toast stays after 60 000 ms", async () => {
    await mount();
    toast.error("e");
    await advance(60_000);
    expect(toasts()).toHaveLength(1);
  });

  it("AC-025-05: hover pauses the clock and resumes with the time left", async () => {
    await mount();
    toast.success("s");
    await tick();
    await advance(3000);
    const t = toasts()[0];
    await fireEvent.mouseEnter(t);
    await advance(10_000);
    expect(toasts()).toHaveLength(1);
    await fireEvent.mouseLeave(t);
    await advance(950);
    expect(toasts()).toHaveLength(1);
    await advance(100);
    expect(toasts()).toHaveLength(0);
  });

  it("AC-025-05: a merge while the pointer is on the toast does not restart the clock", async () => {
    await mount();
    toast.success("s", { key: "k" });
    await tick();
    await advance(3000);
    const t = toasts()[0];
    await fireEvent.mouseEnter(t);
    toast.success("s2", { key: "k" }); // merged while held
    await advance(10_000);
    expect(toasts()).toHaveLength(1);
    await fireEvent.mouseLeave(t);
    await advance(3900);
    expect(toasts()).toHaveLength(1);
    await advance(200);
    expect(toasts()).toHaveLength(0);
  });

  it("AC-025-18: connect is idempotent and a disconnect before listen resolves leaks nothing", async () => {
    toast.disconnect();
    listenStats.calls = 0;
    listenStats.active = 0;
    await Promise.all([toast.connect(), toast.connect()]);
    expect(listenStats.calls).toBe(1);
    toast.disconnect();
    expect(listenStats.active).toBe(0);
    const p = toast.connect();
    toast.disconnect(); // before listen returns
    await p;
    expect(listenStats.active).toBe(0);
  });

  it("AC-025-05: focus inside the toast also pauses", async () => {
    await mount();
    toast.info("i");
    await tick();
    await advance(3000);
    const x = screen.getByRole("button", { name: "Đóng thông báo" });
    x.focus();
    await advance(10_000);
    expect(toasts()).toHaveLength(1);
    x.blur();
    await advance(1001);
    expect(toasts()).toHaveLength(0);
  });

  it("AC-025-06: keeps at most 3, newest at the bottom, drops the oldest non-error", async () => {
    await mount();
    toast.error("A");
    toast.warn("B");
    toast.info("C");
    toast.success("D");
    await tick();
    expect(texts()).toEqual(["A", "C", "D"]);
  });

  it("AC-025-06: when all 3 are errors the oldest error goes", async () => {
    await mount();
    for (const m of ["e1", "e2", "e3", "e4"]) toast.error(m);
    await tick();
    expect(texts()).toEqual(["e2", "e3", "e4"]);
  });

  it("AC-025-07: same kind + message merges: counter, moved last, timer reset", async () => {
    await mount();
    toast.success("same");
    toast.warn("other");
    await tick();
    await advance(3000);
    toast.success("same");
    await tick();
    expect(toasts()).toHaveLength(2);
    expect(texts()).toEqual(["other", "same"]);
    expect(within(toasts()[1]).getByTestId("toast-count")).toHaveTextContent("×2");
    toast.success("same");
    await tick();
    expect(screen.getByTestId("toast-count")).toHaveTextContent("×3");
    await advance(3000);
    expect(texts()).toEqual(["same"]);
    await advance(1000);
    expect(toasts()).toHaveLength(0);
  });

  it("AC-025-07: the same key merges even with a different message", async () => {
    await mount();
    toast.error("one", { key: "k" });
    toast.error("two", { key: "k" });
    await tick();
    expect(toasts()).toHaveLength(1);
    expect(texts()).toEqual(["two"]);
    expect(screen.getByTestId("toast-count")).toHaveTextContent("×2");
  });

  it("AC-025-08: the close button removes only its toast", async () => {
    await mount();
    toast.error("a");
    toast.error("b");
    await tick();
    const btns = screen.getAllByRole("button", { name: "Đóng thông báo" });
    expect(btns[0].querySelector("[data-icon]")).toHaveAttribute("data-icon", "close");
    await fireEvent.click(btns[0]);
    expect(texts()).toEqual(["b"]);
  });

  it("AC-025-09: Esc closes the toast and returns focus to the previous element", async () => {
    const input = document.createElement("input");
    document.body.append(input);
    await mount();
    input.focus();
    toast.error("a");
    await tick();
    const x = screen.getByRole("button", { name: "Đóng thông báo" });
    x.focus();
    expect(document.activeElement).toBe(x);
    await fireEvent.keyDown(x, { key: "Escape" });
    expect(toasts()).toHaveLength(0);
    expect(document.activeElement).toBe(input);
    input.remove();
  });

  it("AC-025-09: Esc falls back to body when the previous element is gone", async () => {
    const input = document.createElement("input");
    document.body.append(input);
    await mount();
    input.focus();
    toast.error("a");
    await tick();
    const x = screen.getByRole("button", { name: "Đóng thông báo" });
    x.focus();
    input.remove();
    await fireEvent.keyDown(x, { key: "Escape" });
    expect(document.activeElement).toBe(document.body);
  });

  it("AC-025-10: the action runs once, then the toast closes", async () => {
    const run = vi.fn();
    await mount();
    toast.error("a", { action: { label: "Thử lại", run } });
    await tick();
    const b = screen.getByRole("button", { name: "Thử lại" });
    await fireEvent.click(b);
    await fireEvent.click(b);
    expect(run).toHaveBeenCalledTimes(1);
    expect(toasts()).toHaveLength(0);
  });

  it("AC-025-11: error is role=alert, the others have no role; region labelled", async () => {
    await mount();
    expect(screen.getByLabelText("Thông báo")).toBe(screen.getByTestId("toaster"));
    toast.error("e");
    toast.warn("w");
    toast.success("s");
    await tick();
    expect(toasts().map((t) => t.getAttribute("role"))).toEqual(["alert", null, null]);
    toast.reset();
    toast.info("i");
    await tick();
    expect(toasts()[0]).not.toHaveAttribute("role");
  });

  it("AC-025-11: toaster-live region exists before any toast, outside the toast list, visually hidden", async () => {
    await mount();
    const live = screen.getByTestId("toaster-live");
    expect(live).toHaveAttribute("role", "status");
    expect(live).toHaveAttribute("aria-live", "polite");
    expect(live).toHaveAttribute("aria-atomic", "true");
    expect(live.textContent?.trim()).toBe("");
    expect(screen.getByTestId("toaster").contains(live)).toBe(false);
    expect(live).not.toHaveAttribute("hidden");
    const css = readFileSync(join(SRC, "components/Toaster.svelte"), "utf8");
    const rule = css.match(/\.live\s*\{[^}]*\}/)?.[0] ?? "";
    expect(rule).toMatch(/clip/);
    expect(rule).toMatch(/width:\s*1px/);
    expect(rule).not.toMatch(/display:\s*none|visibility:\s*hidden/);
  });

  it("AC-025-11: non-error text is written to the region directly, merge N rewrites with xN, error is not", async () => {
    await mount();
    const live = screen.getByTestId("toaster-live");
    toast.error("boom");
    await tick();
    expect(live.textContent?.trim()).toBe("");
    toast.success("Đã chép");
    await tick();
    expect(live.textContent?.trim()).toBe("Đã chép");
    toast.success("Đã chép");
    await tick();
    expect(live.textContent?.trim()).toBe("Đã chép ×2");
    toast.info("khác");
    await tick();
    expect(live.textContent?.trim()).toBe("khác");
  });

  it("AC-025-11: closing clears the region only if it still holds that toast's text", async () => {
    await mount();
    const live = screen.getByTestId("toaster-live");
    toast.success("một");
    await tick();
    const first = toast.items[0].id;
    toast.info("hai");
    await tick();
    toast.dismiss(first);
    await tick();
    expect(live.textContent?.trim()).toBe("hai");
    toast.dismiss(toast.items[0].id);
    await tick();
    expect(live.textContent?.trim()).toBe("");
  });

  it("AC-025-11: closing a toast with the same text as the owner keeps the region", async () => {
    await mount();
    const live = screen.getByTestId("toaster-live");
    toast.success("Đã chép");
    await tick();
    const first = toast.items[0].id;
    toast.info("Đã chép");
    await tick();
    expect(toast.items).toHaveLength(2);
    toast.dismiss(first);
    await tick();
    expect(live.textContent?.trim()).toBe("Đã chép");
  });

  it("AC-025-11: older toasts added in the same tick are not announced later", async () => {
    await mount();
    const live = screen.getByTestId("toaster-live");
    toast.success("cũ");
    toast.info("mới");
    await tick();
    expect(live.textContent?.trim()).toBe("mới");
    toast.dismiss(toast.items[1].id);
    await tick();
    expect(live.textContent?.trim()).toBe("");
  });

  it("AC-025-12: a toast does not steal focus", async () => {
    const input = document.createElement("input");
    document.body.append(input);
    await mount();
    input.focus();
    toast.error("a", { action: { label: "Thử lại", run: () => {} } });
    toast.info("b");
    await tick();
    expect(document.activeElement).toBe(input);
    input.remove();
  });

  it("AC-025-13: long text is cut at 240 chars + ellipsis, full text in title", async () => {
    await mount();
    const long = "x".repeat(1000);
    toast.error(long);
    await tick();
    const msg = toasts()[0].querySelector(".msg") as HTMLElement;
    expect(msg.textContent).toBe(`${"x".repeat(240)}…`);
    expect(msg).toHaveAttribute("title", long);
    const css = readFileSync(join(SRC, "components/Toast.svelte"), "utf8");
    expect(css).toMatch(/overflow-wrap:\s*anywhere/);
  });

  it("AC-025-14: the toast outlives its page and keeps its clock", async () => {
    await mount();
    // A "page" is anything rendered next to the Toaster: unmounting it must not touch toasts.
    const page = render(Toaster);
    toast.warn("w");
    await tick();
    await advance(4000);
    page.unmount();
    expect(toasts()).toHaveLength(1);
    await advance(1999);
    expect(toasts()).toHaveLength(1);
    await advance(1);
    expect(toasts()).toHaveLength(0);
  });

  it("AC-025-16: reduced motion -> animation duration 0; otherwise <= 200 ms", async () => {
    const mm = vi.fn((q: string) => ({
      matches: true,
      media: q,
      addEventListener: () => {},
      removeEventListener: () => {},
    }));
    vi.stubGlobal("matchMedia", mm);
    window.matchMedia = mm as never;
    const r = await mount();
    toast.error("a");
    await tick();
    expect(toasts()[0].style.animationDuration).toBe("0ms");
    r.unmount();
    toast.reset();
    mm.mockImplementation((q: string) => ({
      matches: false,
      media: q,
      addEventListener: () => {},
      removeEventListener: () => {},
    }));
    await mount();
    toast.error("b");
    await tick();
    expect(parseInt(toasts()[0].style.animationDuration, 10)).toBeLessThanOrEqual(200);
    vi.unstubAllGlobals();
  });

  it("AC-025-17: no timer is left once every toast is closed", async () => {
    await mount();
    toast.success("s");
    toast.warn("w");
    toast.error("e");
    await tick();
    const t = toast.items.find((i) => i.kind === "error")!;
    await advance(6000);
    toast.dismiss(t.id);
    await tick();
    expect(toasts()).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("AC-025-18: toast://show from Rust shows a toast, merging by key", async () => {
    await mount();
    await vi.waitFor(() => expect(handlers[TOAST_EVENT]).toBeDefined());
    const stopped = {
      kind: "error",
      code: "pipeline_stopped",
      params: { reason: "capture_failed" },
      key: "pipeline-error",
    };
    handlers[TOAST_EVENT]({ payload: stopped });
    await tick();
    expect(texts()).toEqual(["Dịch đã dừng: Không chụp được vùng dịch."]);
    expect(toasts()[0]).toHaveClass("toast-error");
    handlers[TOAST_EVENT]({ payload: stopped });
    await tick();
    expect(toasts()).toHaveLength(1);
    // Malformed payloads are ignored.
    handlers[TOAST_EVENT]({ payload: { kind: "bogus", code: "x", params: {} } });
    handlers[TOAST_EVENT]({ payload: null });
    await tick();
    expect(toasts()).toHaveLength(1);
  });

  it("AC-025-21: a start refusal from the shortcut / tray shows the error toast in the main window", async () => {
    await mount();
    await vi.waitFor(() => expect(handlers[TOAST_EVENT]).toBeDefined());
    handlers[TOAST_EVENT]({
      payload: { kind: "error", code: "no_region", params: {}, key: "start-no_region" },
    });
    await tick();
    expect(texts()).toEqual(["Chưa có vùng dịch hợp lệ. Hãy chọn vùng trước."]);
    expect(toasts()[0]).toHaveClass("toast-error");
  });

  it("AC-025-21: toast://show for no_region and missing_translate_model carries the same buttons", async () => {
    await mount();
    await vi.waitFor(() => expect(handlers[TOAST_EVENT]).toBeDefined());
    const run = vi.fn();
    toast.setEventActions((code) =>
      code === "no_region"
        ? { action: { label: "Chọn vùng", run } }
        : code === "missing_translate_model"
          ? { action: { label: "Tải model", run }, secondaryAction: { label: "Chỉ đọc chữ", run } }
          : undefined,
    );
    handlers[TOAST_EVENT]({
      payload: { kind: "error", code: "no_region", params: {}, key: "start-no_region" },
    });
    await tick();
    expect(screen.getByRole("button", { name: "Chọn vùng" })).toBeInTheDocument();
    handlers[TOAST_EVENT]({
      payload: { kind: "error", code: "missing_translate_model", params: {}, key: "start-m" },
    });
    await tick();
    expect(screen.getByRole("button", { name: "Tải model" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Chỉ đọc chữ" })).toBeInTheDocument();
  });

  it("AC-025-21: a toast that arrived before the Translate page mounted gets its buttons", async () => {
    await mount();
    await vi.waitFor(() => expect(handlers[TOAST_EVENT]).toBeDefined());
    // ▶ on the region bar: the event comes first, the page registers its buttons after.
    handlers[TOAST_EVENT]({
      payload: {
        kind: "error",
        code: "missing_translate_model",
        params: {},
        key: "start-missing_translate_model",
      },
    });
    await tick();
    expect(screen.queryByRole("button", { name: "Tải model" })).toBeNull();
    const run = vi.fn();
    toast.setEventActions(() => ({
      action: { label: "Tải model", run },
      secondaryAction: { label: "Chỉ đọc chữ", run },
    }));
    await tick();
    expect(screen.getByRole("button", { name: "Tải model" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Chỉ đọc chữ" })).toBeInTheDocument();
  });

  it("AC-025-21: two buttons stack under the text, one button stays inline", async () => {
    await mount();
    toast.error("Chưa có model dịch. Hãy tải trong Thư viện.", {
      key: "two",
      action: { label: "Tải model", run: () => {} },
      secondaryAction: { label: "Chỉ đọc chữ", run: () => {} },
    });
    toast.error("Chưa có vùng.", { key: "one", action: { label: "Chọn vùng", run: () => {} } });
    await tick();
    const [two, one] = toasts();
    expect(two).toHaveClass("stacked");
    expect(one).not.toHaveClass("stacked");
    expect(two.querySelector('[data-testid="toast-actions"]')?.children).toHaveLength(2);
  });

  it("AC-025-20: re-shown window with the error still there merges, no duplicate", async () => {
    await mount();
    await vi.waitFor(() => expect(handlers[TOAST_EVENT]).toBeDefined());
    const text = toastMessage("pipeline_stopped", { reason: "capture_failed" });
    toast.error(text, { key: "pipeline-error" }); // raised by the Translate page
    await tick();
    handlers[TOAST_EVENT]({
      payload: {
        kind: "error",
        code: "pipeline_stopped",
        params: { reason: "capture_failed" },
        key: "pipeline-error",
      },
    });
    await tick();
    expect(toasts()).toHaveLength(1);
    expect(screen.getByTestId("toast-count")).toHaveTextContent("×2");
  });

  it("AC-030-25: the toast text is worded in the UI language at the moment it shows", async () => {
    await mount();
    await vi.waitFor(() => expect(handlers[TOAST_EVENT]).toBeDefined());
    const payload = { kind: "info", code: "copied_source", params: {} };
    handlers[TOAST_EVENT]({ payload });
    await tick();
    expect(texts()).toEqual(["Đã chép chữ gốc"]);
    toast.reset();
    setLocale("en");
    handlers[TOAST_EVENT]({ payload });
    await tick();
    expect(texts()).toEqual(["Copied the original text"]);
    toast.reset();
    setLocale("ja");
    handlers[TOAST_EVENT]({ payload: { ...payload, code: "no_such_code_xyz" } });
    await tick();
    expect(texts()[0]).toContain("no_such_code_xyz");
  });

  it("NFR-025-03: the toast is in the DOM after one render tick", async () => {
    await mount();
    toast.info("hi");
    await tick();
    expect(toasts()).toHaveLength(1);
  });
});
