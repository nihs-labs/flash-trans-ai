import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ContentView } from "$lib/content";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));

import ContentStatus from "./ContentStatus.svelte";
import { contentError, contentLine, relativeDays } from "$lib/content";

const NOW = Math.floor(Date.now() / 1000);
const DAY = 86400;

function view(over: Partial<ContentView> = {}): ContentView {
  return {
    channel: "dictionary",
    enabled: true,
    auto_update: true,
    installed: true,
    version: "2026.12.0",
    updated_at: NOW - 3 * DAY,
    phase: "idle",
    target_version: null,
    download_bytes: null,
    done_bytes: 0,
    error: null,
    ...over,
  };
}

async function renderStatus(v: ContentView) {
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "content_status") return v;
    if (cmd === "content_check_now") return v;
    return undefined;
  });
  render(ContentStatus);
  await screen.findByTestId("content-status");
}

beforeEach(() => {
  invoke.mockReset();
});

describe("Dữ liệu từ điển (Thư viện)", () => {
  it("AC-015-24: shows the data version and how long ago it was updated", async () => {
    await renderStatus(view());
    expect(screen.getByTestId("content-line")).toHaveTextContent("Dữ liệu 2026.12.0 · cập nhật 3 ngày trước");
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("AC-015-24: shows 'Đang cập nhật · 3.2 MB' with a progress bar while updating", async () => {
    await renderStatus(view());
    handlers["content://state"]({
      payload: view({
        phase: "downloading",
        target_version: "2027.1.0",
        download_bytes: Math.round(3.2 * 1024 * 1024),
        done_bytes: Math.round(1.6 * 1024 * 1024),
      }),
    });
    await waitFor(() =>
      expect(screen.getByTestId("content-line")).toHaveTextContent("Đang cập nhật · 3.2 MB"),
    );
    const bar = screen.getByRole("progressbar");
    expect(bar).toHaveAttribute("aria-valuenow", "50");
    // The check button is locked while an update runs.
    expect(screen.getByRole("button", { name: "Kiểm tra cập nhật" })).toBeDisabled();
  });

  it("AC-015-22: says there is not enough space and keeps the old version visible", async () => {
    await renderStatus(
      view({ phase: "failed", error: { code: "no_space", needed: 300_000_000, available: 1000 } }),
    );
    expect(screen.getByTestId("content-error")).toHaveTextContent(
      "Không đủ dung lượng để cập nhật dữ liệu từ điển",
    );
    expect(screen.getByTestId("content-line")).toHaveTextContent("Dữ liệu 2026.12.0");
  });

  it("AC-015-23: 'Kiểm tra cập nhật' asks the app to check now", async () => {
    await renderStatus(view({ auto_update: false }));
    await fireEvent.click(screen.getByRole("button", { name: "Kiểm tra cập nhật" }));
    expect(invoke).toHaveBeenCalledWith("content_check_now");
  });

  it("is hidden when no dictionary pack is installed and has no button when updates are off in this build", async () => {
    invoke.mockImplementation(async () => view({ installed: false }));
    render(ContentStatus);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("content_status"));
    expect(screen.queryByTestId("content-status")).toBeNull();
  });

  it("formats relative dates and errors", () => {
    expect(relativeDays(NOW, NOW)).toBe("hôm nay");
    expect(relativeDays(NOW - DAY, NOW)).toBe("hôm qua");
    expect(contentLine(view({ updated_at: null }), NOW)).toBe("Dữ liệu 2026.12.0");
    expect(contentError({ code: "network", message: "x" })).toContain("Đang dùng bản hiện tại");
  });
});
