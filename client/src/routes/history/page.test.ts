import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

const writeText = vi.fn();
vi.mock("$lib/clipboard", async (orig) => ({
  ...(await orig<typeof import("$lib/clipboard")>()),
  clipboardWrite: (t: string) => writeText(t),
}));

import Page from "./+page.svelte";
import Toaster from "$lib/components/Toaster.svelte";
import { toast } from "$lib/toast.svelte";
import { settings, type Settings } from "$lib/settings.svelte";
import { bothText, rangeStart, type HistoryEntry, type HistoryQuery } from "$lib/history";

const ENTRIES: HistoryEntry[] = [
  {
    id: 2,
    at_ms: Date.UTC(2026, 10, 20, 9, 30),
    source_text: "猫が好きです",
    translation: "Tôi thích mèo",
    source_lang: "ja",
    target_lang: "vi",
    model: "qwen3-4b",
    region: "Phim",
  },
  {
    id: 1,
    at_ms: Date.UTC(2026, 10, 19, 9, 30),
    source_text: "Good morning",
    translation: "Chào buổi sáng",
    source_lang: "en",
    target_lang: "vi",
    model: "qwen3-4b",
    region: null,
  },
];

function backend(opts: { enabled?: boolean } = {}) {
  settings.set({
    history: { enabled: opts.enabled ?? true, retention_days: 90 },
    background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
    appearance: { theme: "system", frame_color: "" },
  } as Settings);
  invoke.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case "history_search":
        return { entries: ENTRIES, has_more: false };
      case "history_delete":
      case "history_clear":
        return undefined;
      case "settings_get":
        return settings.value;
      default:
        throw new Error(cmd);
    }
  });
}

const searches = () =>
  invoke.mock.calls
    .filter((c) => c[0] === "history_search")
    .map((c) => (c[1] as { query: HistoryQuery }).query);

beforeEach(() => {
  invoke.mockReset();
  writeText.mockReset();
  writeText.mockResolvedValue(undefined);
  toast.reset();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("Lịch sử dịch", () => {
  it("AC-009-04: typing searches source and translation; date and language pair filter", async () => {
    backend();
    render(Page);
    expect(await screen.findByText("Tôi thích mèo")).toBeInTheDocument();
    expect(searches()[0]).toMatchObject({ text: "", from_ms: null, source_lang: null, target_lang: null });

    await fireEvent.input(screen.getByRole("searchbox", { name: "Tìm trong lịch sử" }), {
      target: { value: "meo" },
    });
    await waitFor(() => expect(searches().at(-1)).toMatchObject({ text: "meo" }));

    await fireEvent.change(screen.getByRole("combobox", { name: "Cặp ngôn ngữ" }), {
      target: { value: "ja-vi" },
    });
    await waitFor(() =>
      expect(searches().at(-1)).toMatchObject({ text: "meo", source_lang: "ja", target_lang: "vi" }),
    );

    await fireEvent.change(screen.getByRole("combobox", { name: "Thời gian" }), {
      target: { value: "7d" },
    });
    await waitFor(() => expect(searches().at(-1)?.from_ms).toBe(rangeStart("7d")));
  });

  it("AC-009-04: date ranges start at local midnight", () => {
    const now = new Date(2026, 10, 20, 15, 0);
    const midnight = new Date(2026, 10, 20).getTime();
    expect(rangeStart("all", now)).toBeNull();
    expect(rangeStart("today", now)).toBe(midnight);
    expect(rangeStart("7d", now)).toBe(midnight - 6 * 86_400_000);
    expect(rangeStart("30d", now)).toBe(midnight - 29 * 86_400_000);
  });

  it("AC-009-05: copy translation or both, with a stable 'Đã chép' label", async () => {
    backend();
    render(Page);
    const items = await screen.findAllByRole("listitem");
    const first = items[0];
    const copyT = within(first).getByTestId("copy-translation");
    const copyB = within(first).getByTestId("copy-both");

    await fireEvent.click(copyT);
    expect(writeText).toHaveBeenLastCalledWith("Tôi thích mèo");
    await waitFor(() => expect(within(copyT).getByTestId("label")).toHaveTextContent("Đã chép"));
    // AC-011-12: the other label stays laid out (hidden), so the button keeps its size.
    expect(copyT.querySelector(".ghost")).toHaveTextContent("Chép");

    await fireEvent.click(copyB);
    expect(writeText).toHaveBeenLastCalledWith("猫が好きです\nTôi thích mèo");
    expect(bothText(ENTRIES[0])).toBe("猫が好きです\nTôi thích mèo");
    await waitFor(() => expect(within(copyB).getByTestId("label")).toHaveTextContent("Đã chép"));
    expect(copyB.querySelector(".ghost")).toHaveTextContent("Chép cả hai");
  });

  it("AC-009-12: Chép gốc comes first, copies the source once, label is stable", async () => {
    backend();
    render(Page);
    const first = (await screen.findAllByRole("listitem"))[0];
    const names = within(first)
      .getAllByRole("button")
      .map((b) => b.getAttribute("data-testid"));
    expect(names.slice(0, 3)).toEqual(["copy-source", "copy-translation", "copy-both"]);
    const copyS = within(first).getByRole("button", { name: "Chép chữ gốc" });
    await fireEvent.click(copyS);
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(writeText).toHaveBeenCalledWith("猫が好きです");
    expect(within(copyS).getByTestId("label")).toHaveTextContent("Đã chép");
    expect(copyS.querySelector(".ghost")).toHaveTextContent("Chép gốc");
    expect(copyS.getAttribute("aria-label")).toBe("Đã chép");
  });

  it("AC-009-12: a failed copy raises the error toast without the copied text", async () => {
    backend();
    writeText.mockRejectedValue("denied");
    render(Toaster);
    render(Page);
    const first = (await screen.findAllByRole("listitem"))[0];
    await fireEvent.click(within(first).getByTestId("copy-source"));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Không chép được vào clipboard.");
    expect(alert.textContent).not.toContain("猫が好きです");
    expect(within(first).getByTestId("copy-source")).toHaveTextContent("Chép gốc");
  });

  it("AC-009-06: 'Xoá toàn bộ' asks for confirmation, then wipes everything", async () => {
    backend();
    render(Page);
    await screen.findByText("Tôi thích mèo");
    await fireEvent.click(screen.getByTestId("history-clear"));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Huỷ" }));
    expect(invoke).not.toHaveBeenCalledWith("history_clear");

    await fireEvent.click(screen.getByTestId("history-clear"));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Xoá toàn bộ" }));
    expect(invoke).toHaveBeenCalledWith("history_clear");
    expect(await screen.findByTestId("history-empty")).toHaveTextContent("Chưa có bản dịch nào được lưu");
  });

  it("AC-009-06: one entry can be deleted", async () => {
    backend();
    render(Page);
    const items = await screen.findAllByRole("listitem");
    await fireEvent.click(within(items[1]).getByRole("button", { name: "Xoá mục này" }));
    expect(invoke).toHaveBeenCalledWith("history_delete", { id: 1 });
    await waitFor(() => expect(screen.queryByText("Chào buổi sáng")).not.toBeInTheDocument());
  });

  it("AC-009-01: shows that saving is off with a link to the setting", async () => {
    backend({ enabled: false });
    render(Page);
    expect(await screen.findByTestId("history-off")).toHaveTextContent("Đang tắt lưu lịch sử");
  });
});
