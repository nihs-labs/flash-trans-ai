// SPEC-057 — the Microsoft Store build shows no update UI.
import { render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => {}),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ close: vi.fn() }) }));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/") } }));

import VersionBadge from "./VersionBadge.svelte";
import UpdateBanner from "./UpdateBanner.svelte";
import UpdateGate from "./UpdateGate.svelte";
import UpdateDialogs from "./UpdateDialogs.svelte";
import DownloadPageButton from "./DownloadPageButton.svelte";
import { distribution } from "$lib/distribution.svelte";
import vi_ from "../i18n/locales/vi.json";
import en_ from "../i18n/locales/en.json";
import ja_ from "../i18n/locales/ja.json";
import { installErrorMessage, update, type UpdateView } from "$lib/update.svelte";

const STALE: UpdateView = {
  current: "1.0.0",
  status: "available",
  latest: "9.0.0",
  min_supported: "9.0.0",
  message: { en: "Update" },
  release_notes: { en: "New things" },
  dismissed: false,
  just_updated_from: "0.9.0",
  last_checked_ok_at: 1,
  server_unreachable: true,
  download_url: "https://example.com/releases",
};

function mode(dist: "store" | "direct") {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => (cmd === "app_distribution" ? dist : undefined));
  distribution.reset();
  update.dialog = null;
  update.installError = null;
}

beforeEach(() => {
  mode("direct");
});

describe("SPEC-057 UI", () => {
  it("AC-057-14: the Store build shows the 'updated through the Store' line and no update controls", async () => {
    mode("store");
    await distribution.load();
    update.view = { ...STALE, status: "required" };
    render(VersionBadge);
    expect(screen.getByTestId("store-managed")).toHaveTextContent(
      "Bản này được cập nhật qua Microsoft Store",
    );
    expect(screen.queryByRole("button")).toBeNull();
    render(UpdateBanner);
    expect(screen.queryByTestId("update-banner")).toBeNull();
    render(UpdateGate);
    expect(screen.queryByTestId("update-gate")).toBeNull();
    update.dialog = "all";
    render(UpdateDialogs);
    expect(screen.queryByRole("dialog")).toBeNull();
    render(DownloadPageButton);
    expect(screen.queryByRole("button", { name: /Tải|trang web/ })).toBeNull();
    // Whatever the core sent, the view the UI reads says "unknown".
    expect(update.view?.status).toBe("unknown");
    expect(update.view?.download_url).toBeNull();
  });

  it("AC-057-14: the direct build is unchanged", async () => {
    mode("direct");
    await distribution.load();
    update.view = { ...STALE, status: "available", server_unreachable: false };
    render(UpdateBanner);
    expect(screen.getByTestId("update-banner")).toBeInTheDocument();
    expect(update.view?.status).toBe("available");
    expect(screen.queryByTestId("store-managed")).toBeNull();
  });

  it("AC-057-14: store_managed errors are worded and every language has the line", async () => {
    expect(installErrorMessage({ code: "store_managed" })).toBe("Bản này được cập nhật qua Microsoft Store");
    for (const json of [vi_, en_, ja_] as Record<string, string>[]) {
      expect(json["store.managed_by_store"]).toBeTruthy();
      expect(json["store.autostart_unavailable"]).toBeTruthy();
    }
  });

  it("AC-057-14: the distribution is asked once and a failure means direct", async () => {
    mode("store");
    invoke.mockImplementation(async () => {
      throw new Error("no ipc");
    });
    await distribution.load();
    await distribution.load();
    expect(distribution.isStore).toBe(false);
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
  });
});
