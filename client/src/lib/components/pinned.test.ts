import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));

import PinnedRegions from "./PinnedRegions.svelte";
import type { PinnedRegion } from "$lib/history";
import type { PhysicalRegion } from "$lib/region-api";

const region = (x: number, monitor = "built-in"): PhysicalRegion => ({
  x,
  y: 100,
  width: 800,
  height: 120,
  monitor_id: monitor,
  monitor_name: monitor === "built-in" ? "Màn hình chính" : "DELL",
  scale_factor: 2,
});

let pins: PinnedRegion[];

function backend(initial: PinnedRegion[] = []) {
  pins = structuredClone(initial);
  invoke.mockImplementation(async (cmd: string, args?: { name?: string; id?: number }) => {
    switch (cmd) {
      case "pinned_list":
        return pins;
      case "pinned_add":
        if (pins.length >= 9) throw { code: "full", max: 9 };
        pins = [...pins, { id: pins.length + 1, name: args!.name!.trim(), region: region(0) }];
        return pins;
      case "pinned_remove":
        pins = pins.filter((p) => p.id !== args!.id);
        return pins;
      case "pinned_select": {
        const p = pins.find((x) => x.id === args!.id)!;
        if (p.region.monitor_id === "gone") throw { code: "monitor_disconnected", monitor_name: "DELL" };
        return { region: p.region, status: "valid", frame_visible: true, selecting: false };
      }
      default:
        throw new Error(cmd);
    }
  });
}

beforeEach(() => {
  invoke.mockReset();
});

describe("Vùng đã ghim", () => {
  it("AC-009-07: pins the current region under a name", async () => {
    backend();
    render(PinnedRegions, { current: region(0), canPin: true, os: "macos" });
    await fireEvent.click(await screen.findByTestId("pin-start"));
    const input = screen.getByTestId("pin-name");
    expect(input).toHaveValue("Vùng 1");
    await fireEvent.input(input, { target: { value: "Phim" } });
    await fireEvent.click(screen.getByTestId("pin-save"));
    expect(invoke).toHaveBeenCalledWith("pinned_add", { name: "Phim" });
    expect(await screen.findByText("Phim")).toBeInTheDocument();
  });

  it("AC-009-07: a 10th pin is refused with a hint to remove one", async () => {
    backend(Array.from({ length: 9 }, (_, i) => ({ id: i + 1, name: `Vùng ${i + 1}`, region: region(i) })));
    render(PinnedRegions, { current: region(0), canPin: true, os: "macos" });
    await screen.findByText("Vùng 9");
    await fireEvent.click(screen.getByTestId("pin-start"));
    expect(screen.getByTestId("pinned-error")).toHaveTextContent("Đã ghim tối đa 9 vùng. Hãy xoá bớt");
    expect(invoke).not.toHaveBeenCalledWith("pinned_add", expect.anything());

    await fireEvent.click(screen.getByRole("button", { name: "Bỏ ghim Vùng 1" }));
    expect(invoke).toHaveBeenCalledWith("pinned_remove", { id: 1 });
    await waitFor(() => expect(screen.queryByText("Vùng 1")).not.toBeInTheDocument());
  });

  it("AC-009-08: choosing a pin makes it the current region; key hints follow the OS", async () => {
    backend([
      { id: 1, name: "Phim", region: region(0) },
      { id: 2, name: "Game", region: region(500, "external") },
    ]);
    render(PinnedRegions, { current: region(0), canPin: true, os: "windows" });
    const items = await screen.findAllByRole("listitem");
    expect(items[0]).toHaveClass("active");
    expect(within(items[1]).getByLabelText("Phím tắt")).toHaveTextContent("CtrlAlt2");
    await fireEvent.click(within(items[1]).getByTestId("pin-select"));
    expect(invoke).toHaveBeenCalledWith("pinned_select", { id: 2 });
    expect(screen.queryByTestId("pinned-error")).not.toBeInTheDocument();
  });

  it("AC-009-10: key hints are hidden when the shortcut group is off", async () => {
    backend([{ id: 1, name: "Phim", region: region(0) }]);
    render(PinnedRegions, { current: null, canPin: false, os: "macos", shortcuts: false });
    await screen.findByText("Phim");
    expect(screen.queryByLabelText("Phím tắt")).not.toBeInTheDocument();
  });

  it("AC-009-09: a pin on an unplugged monitor reports it and the region stays", async () => {
    backend([{ id: 1, name: "Màn phụ", region: region(0, "gone") }]);
    render(PinnedRegions, { current: null, canPin: false, os: "macos" });
    await fireEvent.click(await screen.findByTestId("pin-select"));
    expect(await screen.findByTestId("pinned-error")).toHaveTextContent(
      "Màn hình chứa vùng này không còn kết nối.",
    );
    // Same message when the shortcut (handled in the core) fails.
    handlers["pinned://error"]({ payload: "Màn hình chứa vùng này không còn kết nối." });
    expect(screen.getByTestId("pinned-error")).toHaveTextContent("không còn kết nối");
  });
});
