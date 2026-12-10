import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import TranslationCacheSetting from "./TranslationCacheSetting.svelte";
import { formatMb, usageLine } from "$lib/tcache";

const MB = 1024 * 1024;

function backend(stats: Record<string, unknown> = {}) {
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "tcache_stats") {
      return { enabled: true, state: "ok", bytes: 3.2 * MB, limit_bytes: 20 * MB, ...stats };
    }
    if (cmd === "tcache_clear") return undefined;
    throw new Error(cmd);
  });
}

const calls = (name: string) => invoke.mock.calls.filter((c) => c[0] === name).length;

beforeEach(() => {
  invoke.mockReset();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("SPEC-037 Cài đặt > Riêng tư", () => {
  it("AC-037-54: shows the switch, the usage line with a decimal comma and the clear button", async () => {
    backend();
    render(TranslationCacheSetting, { enabled: true, onchange: () => {} });
    expect(screen.getByText("Nhớ bản dịch trên máy này", { selector: ".t" })).toBeTruthy();
    expect(
      screen.getByText(
        "Bản dịch được mã hoá và lưu trên máy để lần sau hiện ngay. Không gửi đi đâu. Tự xoá sau 30 ngày không dùng.",
      ),
    ).toBeTruthy();
    expect((await screen.findByTestId("tcache-usage")).textContent).toBe("Đang dùng 3,2 MB / 20 MB");
    expect(screen.getByRole("button", { name: "Xoá bộ nhớ dịch" })).toBeTruthy();
  });

  it("AC-037-54: the switch reports the new value", async () => {
    backend();
    const onchange = vi.fn();
    render(TranslationCacheSetting, { enabled: true, onchange });
    await screen.findByTestId("tcache-usage");
    await fireEvent.click(screen.getByRole("button", { name: "Tắt" }));
    expect(onchange).toHaveBeenCalledWith(false);
  });

  it("AC-037-54: sizes are shown with one decimal", () => {
    expect(formatMb(0)).toBe("0,0");
    expect(formatMb(1.25 * MB)).toBe("1,3");
    expect(usageLine({ bytes: 20 * MB, limit_bytes: 20 * MB })).toBe("Đang dùng 20,0 MB / 20 MB");
  });

  it("AC-037-55: the size is read once when shown, never polled, and once more after a clear", async () => {
    vi.useFakeTimers();
    backend();
    render(TranslationCacheSetting, { enabled: true, onchange: () => {} });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(calls("tcache_stats")).toBe(1);
    await fireEvent.click(screen.getByTestId("tcache-clear"));
    await fireEvent.click(screen.getByRole("button", { name: "Xoá" }));
    await vi.advanceTimersByTimeAsync(60_000);
    expect(calls("tcache_clear")).toBe(1);
    expect(calls("tcache_stats")).toBe(2);
  });

  it("AC-037-56: asks before clearing and Huỷ calls nothing", async () => {
    backend();
    render(TranslationCacheSetting, { enabled: true, onchange: () => {} });
    await screen.findByTestId("tcache-usage");
    await fireEvent.click(screen.getByTestId("tcache-clear"));
    expect(screen.getByText("Xoá toàn bộ bản dịch đã nhớ trên máy này? Không hoàn tác được.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Xoá" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Huỷ" }));
    expect(calls("tcache_clear")).toBe(0);
    expect(screen.queryByText(/Không hoàn tác được/)).toBeNull();
    await fireEvent.click(screen.getByTestId("tcache-clear"));
    await fireEvent.click(screen.getByRole("button", { name: "Xoá" }));
    await waitFor(() => expect(calls("tcache_clear")).toBe(1));
  });

  it("AC-037-59: when the disk is unusable the switch stays and an info line explains, not an alert", async () => {
    backend({ state: "unavailable", bytes: 0 });
    render(TranslationCacheSetting, { enabled: true, onchange: () => {} });
    const note = await screen.findByTestId("tcache-unavailable");
    expect(note.textContent?.trim()).toBe(
      "Không dùng được bộ nhớ dịch trên đĩa lúc này — app vẫn dịch bình thường.",
    );
    expect(note.getAttribute("role")).toBeNull();
    expect(screen.getByRole("button", { name: "Bật" })).toBeTruthy();
  });

  it("AC-037-52: switched off, the size and the clear button are still there", async () => {
    backend({ enabled: false, state: "off", bytes: 2 * MB });
    render(TranslationCacheSetting, { enabled: false, onchange: () => {} });
    expect((await screen.findByTestId("tcache-usage")).textContent).toBe("Đang dùng 2,0 MB / 20 MB");
    expect(screen.queryByTestId("tcache-unavailable")).toBeNull();
    expect(screen.getByTestId("tcache-clear")).toBeTruthy();
  });

  it.skip("AC-037-61: the AI server mode shows 'Không dùng khi dịch bằng máy chủ AI nội bộ' (waits for SPEC-029)", () => {});
});
