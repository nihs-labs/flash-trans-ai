// SPEC-013 — version display, banner, forced update gate, release notes.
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
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ close: vi.fn() }) }));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/") } }));

import AppShell from "./AppShell.svelte";
import VersionBadge from "./VersionBadge.svelte";
import UpdateBanner from "./UpdateBanner.svelte";
import UpdateGate from "./UpdateGate.svelte";
import Toaster from "./Toaster.svelte";
import { toast } from "$lib/toast.svelte";
import UpdateDialogs from "./UpdateDialogs.svelte";
import ReleaseNotesDialog from "./ReleaseNotesDialog.svelte";
import { formatDate } from "$lib/i18n/index.svelte";
import { formatCheckedAt, update, type UpdateView } from "$lib/update.svelte";
import { createRawSnippet } from "svelte";

const VIEW: UpdateView = {
  current: "0.1.0",
  status: "up_to_date",
  latest: "0.1.0",
  min_supported: "0.0.0",
  message: null,
  release_notes: null,
  dismissed: false,
  just_updated_from: null,
  last_checked_ok_at: null,
  server_unreachable: false,
  download_url: null,
};
const NOTES = [
  {
    version: "0.3.1",
    channel: "stable",
    date: "2026-11-18",
    summary: { vi: "Đọc chữ dọc tốt hơn" },
    items: [
      { type: "new", text: { vi: "Nhận diện chữ dọc", en: "Vertical text" } },
      { type: "improved", text: { en: "Faster translation" } },
      { type: "fixed", text: { vi: "<script>alert(1)</script>" } },
    ],
  },
  { version: "0.2.0", channel: "stable", date: "2026-11-02", summary: { vi: "Model mới" }, items: [] },
];

function setView(v: Partial<UpdateView>) {
  update.view = { ...VIEW, ...v };
  update.dialog = null;
  update.installError = null;
  update.installing = false;
  update.progress = null;
  update.checking = false;
  update.openError = null;
}

beforeEach(() => {
  toast.reset();
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "releases_get") return NOTES;
    if (cmd === "update_dismiss") return { ...update.view, dismissed: true };
    if (cmd === "update_mark_seen") return { ...update.view, just_updated_from: null };
    return undefined;
  });
});

describe("SPEC-013 UI", () => {
  it("AC-013-01: sidebar shows version and its status", async () => {
    setView({ status: "up_to_date" });
    render(AppShell, {
      version: "0.1.0",
      footer: createRawSnippet(() => ({ render: () => "<span></span>" })),
      children: createRawSnippet(() => ({ render: () => "<p>x</p>" })),
    });
    expect(screen.getByTestId("app-version")).toHaveTextContent("Phiên bản 0.1.0");

    const { unmount } = render(VersionBadge);
    expect(screen.getByRole("button", { name: "Mới nhất" })).toBeInTheDocument();
    unmount();
    setView({ status: "available", latest: "0.3.1" });
    render(VersionBadge);
    await fireEvent.click(screen.getByRole("button", { name: "Có bản 0.3.1" }));
    expect(update.dialog).toBe("before");
  });

  it("AC-013-01: unknown status shows no badge", () => {
    setView({ status: "unknown", latest: null });
    const { container } = render(VersionBadge);
    expect(container.querySelector("button")).toBeNull();
  });

  it("AC-013-05: required version shows a blocking screen", () => {
    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0" });
    render(UpdateGate);
    expect(screen.getByTestId("update-gate")).toBeInTheDocument();
    expect(screen.getByRole("alertdialog", { name: "Cần cập nhật để tiếp tục" })).toBeInTheDocument();
  });

  it("AC-013-05: the app shell is inert behind the gate and Thoát quits the app", async () => {
    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0" });
    render(AppShell, {
      version: "0.1.0",
      inert: true,
      children: createRawSnippet(() => ({ render: () => "<p>x</p>" })),
    });
    expect(screen.getByTestId("app-shell")).toHaveAttribute("inert");
    render(UpdateGate);
    await fireEvent.click(screen.getByRole("button", { name: /Thoát/ }));
    expect(invoke).toHaveBeenCalledWith("app_quit");
  });

  it("AC-013-06: gate shows versions, server message, and two actions", () => {
    setView({
      status: "required",
      current: "0.1.0",
      latest: "0.3.1",
      min_supported: "0.2.0",
      message: { vi: "Định dạng model thay đổi", en: "Model format changed" },
    });
    render(UpdateGate);
    const gate = screen.getByTestId("update-gate");
    expect(gate).toHaveTextContent("0.1.0");
    expect(gate).toHaveTextContent("0.3.1");
    expect(gate).toHaveTextContent("Bản thấp nhất còn dùng được: 0.2.0");
    expect(gate).toHaveTextContent("model và cài đặt được giữ nguyên");
    expect(screen.getByTestId("gate-message")).toHaveTextContent("Định dạng model thay đổi");
    expect(within(gate).getByRole("button", { name: /Thoát/ })).toBeInTheDocument();
    expect(within(gate).getByRole("button", { name: /Cập nhật ngay/ })).toBeInTheDocument();
  });

  it("AC-013-07: install shows download progress", async () => {
    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0" });
    let resolve: () => void = () => {};
    invoke.mockImplementation((cmd: string) =>
      cmd === "update_install" ? new Promise<void>((r) => (resolve = r)) : undefined,
    );
    render(UpdateGate);
    await fireEvent.click(screen.getByRole("button", { name: /Cập nhật ngay/ }));
    expect(invoke).toHaveBeenCalledWith("update_install");
    handlers["update://progress"]?.({ payload: { downloaded: 20 * 1024 * 1024, total: 40 * 1024 * 1024 } });
    update.progress = { downloaded: 20 * 1024 * 1024, total: 40 * 1024 * 1024 };
    expect(await screen.findByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");
    expect(screen.getByTestId("update-gate")).toHaveTextContent("20.0 MB / 40.0 MB");
    resolve();
  });

  it("AC-013-07: a bad signature is reported and can be retried", async () => {
    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0" });
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "install", message: "signature verification failed" };
    });
    render(UpdateGate);
    await fireEvent.click(screen.getByRole("button", { name: /Cập nhật ngay/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Không cài được bản cập nhật");
    expect(screen.getByRole("button", { name: /Thử lại/ })).toBeEnabled();
  });

  it("AC-022-41: a .deb install is told to download the new package instead of updating in place", async () => {
    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0" });
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "package_managed" };
    });
    render(UpdateGate);
    await fireEvent.click(screen.getByRole("button", { name: /Cập nhật ngay/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Bản cài bằng gói .deb: tải gói .deb mới để cập nhật",
    );
  });

  it("AC-022-62: an .msi install is told to ask the administrator for the new .msi", async () => {
    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0" });
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "msi_managed" };
    });
    render(UpdateGate);
    await fireEvent.click(screen.getByRole("button", { name: /Cập nhật ngay/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Bản cài bằng gói .msi (cài cho mọi người dùng): nhờ quản trị viên cài gói .msi mới",
    );
  });

  it("AC-013-08: network failure during download stays on the gate with retry", async () => {
    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0" });
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "network", message: "offline" };
    });
    render(UpdateGate);
    await fireEvent.click(screen.getByRole("button", { name: /Cập nhật ngay/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Không kết nối được máy chủ cập nhật");
    expect(screen.getByTestId("update-gate")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Thử lại/ })).toBeInTheDocument();
  });

  it("AC-013-09: optional update banner with Cập nhật / Để sau", async () => {
    setView({ status: "available", latest: "0.3.1", release_notes: { vi: "Nhanh hơn" } });
    render(UpdateBanner);
    const b = screen.getByTestId("update-banner");
    expect(b).toHaveTextContent("Có phiên bản mới 0.3.1");
    expect(b).toHaveTextContent("Nhanh hơn");
    await fireEvent.click(within(b).getByRole("button", { name: "Để sau" }));
    expect(invoke).toHaveBeenCalledWith("update_dismiss", { version: "0.3.1" });
    await waitFor(() => expect(screen.queryByTestId("update-banner")).toBeNull());
  });

  it("AC-013-15: 'Xem có gì mới' lists notes between current and latest", async () => {
    setView({ status: "available", current: "0.1.0", latest: "0.3.1" });
    render(UpdateBanner);
    render(UpdateDialogs);
    await fireEvent.click(screen.getByRole("button", { name: "Xem có gì mới" }));
    const dlg = await screen.findByTestId("release-notes");
    expect(invoke).toHaveBeenCalledWith("releases_get", { after: "0.1.0", upto: "0.3.1" });
    expect(within(dlg).getByText("Có gì mới trong bản 0.3.1")).toBeInTheDocument();
    const rel = await within(dlg).findAllByTestId("release");
    expect(rel.map((r) => r.querySelector("b")?.textContent)).toEqual(["0.3.1", "0.2.0"]);
    expect(within(dlg).getByRole("button", { name: "Để sau" })).toBeInTheDocument();
    expect(within(dlg).getByRole("button", { name: /Cập nhật/ })).toBeInTheDocument();
  });

  it("AC-013-15: in the gate, the notes dialog only offers 'Cập nhật ngay'", async () => {
    setView({ status: "required", current: "0.1.0", latest: "0.3.1", min_supported: "0.2.0" });
    update.dialog = "before";
    render(UpdateDialogs);
    const dlg = await screen.findByTestId("release-notes");
    expect(within(dlg).queryByRole("button", { name: "Để sau" })).toBeNull();
    expect(within(dlg).queryByRole("button", { name: "Đóng" })).toBeNull();
    expect(within(dlg).getByRole("button", { name: /Cập nhật ngay/ })).toBeInTheDocument();
  });

  it("AC-013-16: first launch after an update shows notes once", async () => {
    setView({ status: "up_to_date", current: "0.3.1", latest: "0.3.1", just_updated_from: "0.1.0" });
    render(UpdateDialogs);
    const dlg = await screen.findByTestId("release-notes");
    expect(within(dlg).getByText("Đã cập nhật lên 0.3.1")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("releases_get", { after: "0.1.0", upto: "0.3.1" });
    expect(await within(dlg).findByText("Đang dùng")).toBeInTheDocument();
    await fireEvent.click(within(dlg).getByRole("button", { name: "Bắt đầu dùng" }));
    expect(invoke).toHaveBeenCalledWith("update_mark_seen");
    await waitFor(() => expect(screen.queryByTestId("release-notes")).toBeNull());
  });

  it("AC-013-17: items are labelled by kind, localized, and rendered as plain text", async () => {
    render(ReleaseNotesDialog, { mode: "all", current: "0.3.1", onclose: () => {} });
    const dlg = await screen.findByTestId("release-notes");
    await within(dlg).findAllByTestId("release");
    for (const label of ["Mới", "Cải thiện", "Sửa lỗi"])
      expect(within(dlg).getByText(label)).toBeInTheDocument();
    expect(within(dlg).getByText("Nhận diện chữ dọc")).toBeInTheDocument();
    expect(within(dlg).getByText("Faster translation")).toBeInTheDocument();
    expect(within(dlg).getByText("<script>alert(1)</script>")).toBeInTheDocument();
    expect(dlg.querySelector("script")).toBeNull();
  });

  it("AC-013-18: clicking the version opens the full version list", async () => {
    setView({ status: "up_to_date", current: "0.3.1", latest: "0.3.1" });
    const onversionclick = vi.fn(() => (update.dialog = "all"));
    render(AppShell, {
      version: "0.3.1",
      onversionclick,
      children: createRawSnippet(() => ({ render: () => "<p>x</p>" })),
    });
    render(UpdateDialogs);
    await fireEvent.click(screen.getByTestId("app-version"));
    const dlg = await screen.findByTestId("release-notes");
    expect(within(dlg).getByText("Lịch sử phiên bản")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("releases_get", { after: null, upto: null });
    expect(await within(dlg).findByText("Đang dùng")).toBeInTheDocument();
  });

  it("AC-013-19: offline notes show a retry", async () => {
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "releases_get") throw { code: "network" };
    });
    render(ReleaseNotesDialog, {
      mode: "before",
      current: "0.1.0",
      latest: "0.3.1",
      oninstall: () => {},
      onclose: () => {},
    });
    const dlg = await screen.findByTestId("release-notes");
    expect(await within(dlg).findByText("Chưa tải được ghi chú phát hành.")).toBeInTheDocument();
    invoke.mockImplementation(async () => NOTES);
    await fireEvent.click(within(dlg).getByRole("button", { name: /Thử lại/ }));
    expect(await within(dlg).findAllByTestId("release")).toHaveLength(2);
    expect(within(dlg).getByRole("button", { name: /Cập nhật/ })).toBeEnabled();
  });

  it("AC-013-21: gate stays up when the server is unreachable, with retry and download page", async () => {
    const ok = Date.UTC(2026, 10, 18, 9, 30) / 1000;
    setView({
      status: "required",
      latest: "0.3.1",
      min_supported: "0.2.0",
      server_unreachable: true,
      last_checked_ok_at: ok,
      download_url: "https://github.com/nihs-labs/flash-trans-ai/releases",
    });
    render(UpdateGate);
    const gate = screen.getByRole("alertdialog", { name: "Cần cập nhật để tiếp tục" });
    expect(gate).toHaveTextContent("Không kết nối được máy chủ cập nhật");
    expect(gate).toHaveTextContent(`Lần kiểm tra thành công gần nhất: ${formatCheckedAt(ok)}`);
    expect(formatCheckedAt(ok)).toBe(formatDate(ok * 1000));

    await fireEvent.click(within(gate).getByRole("button", { name: /Tải bản mới từ trang web/ }));
    expect(invoke).toHaveBeenCalledWith("update_open_download_page");

    // Still down: stays blocked.
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "update_check_now" ? { ...update.view, server_unreachable: true } : undefined,
    );
    await fireEvent.click(within(gate).getByRole("button", { name: /Thử lại/ }));
    expect(invoke).toHaveBeenCalledWith("update_check_now");
    expect(screen.getByTestId("update-gate")).toBeInTheDocument();

    // Server back with a lowered min_supported (AC-013-23): unblocked.
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "update_check_now"
        ? { ...update.view, status: "available", min_supported: "0.0.0", server_unreachable: false }
        : undefined,
    );
    await fireEvent.click(within(gate).getByRole("button", { name: /Thử lại/ }));
    await waitFor(() => expect(screen.queryByTestId("update-gate")).toBeNull());
  });

  it("AC-013-21: failed install offers the download page; no URL hides the button", async () => {
    setView({
      status: "required",
      latest: "0.3.1",
      min_supported: "0.2.0",
      download_url: "https://github.com/nihs-labs/flash-trans-ai/releases",
    });
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "network", message: "offline" };
    });
    const { unmount } = render(UpdateGate);
    expect(screen.queryByRole("button", { name: /Tải bản mới từ trang web/ })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: /Cập nhật ngay/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Không kết nối được máy chủ cập nhật");
    expect(screen.getByTestId("gate-offline")).toHaveTextContent("Chưa kiểm tra thành công lần nào");
    expect(screen.getByRole("button", { name: /Tải bản mới từ trang web/ })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: /Thử lại/ }));
    expect(invoke.mock.calls.filter(([c]) => c === "update_install")).toHaveLength(2);
    unmount();

    setView({ status: "required", latest: "0.3.1", min_supported: "0.2.0", server_unreachable: true });
    render(UpdateGate);
    expect(screen.getByTestId("update-gate")).toHaveTextContent("Không kết nối được máy chủ cập nhật");
    expect(screen.queryByRole("button", { name: /Tải bản mới từ trang web/ })).toBeNull();
    expect(screen.getByRole("button", { name: /Thử lại/ })).toBeInTheDocument();
  });

  it("AC-013-22: unreachable server keeps the cached badge and banner without errors", async () => {
    setView({
      status: "available",
      latest: "0.3.1",
      server_unreachable: true,
      download_url: "https://github.com/nihs-labs/flash-trans-ai/releases",
    });
    render(Toaster);
    render(VersionBadge);
    render(UpdateBanner);
    render(UpdateGate);
    expect(screen.getByRole("button", { name: "Có bản 0.3.1" })).toBeInTheDocument();
    const b = screen.getByTestId("update-banner");
    expect(b).toHaveTextContent("Có phiên bản mới 0.3.1");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(within(b).queryByRole("button", { name: /Tải từ trang web/ })).toBeNull();

    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "network", message: "offline" };
    });
    await fireEvent.click(within(b).getByRole("button", { name: "Cập nhật" }));
    const err = await screen.findByRole("alert");
    expect(err).toHaveTextContent("Không kết nối được máy chủ cập nhật");
    await fireEvent.click(within(b).getByRole("button", { name: /Tải từ trang web/ }));
    expect(invoke).toHaveBeenCalledWith("update_open_download_page");
    await fireEvent.click(within(err).getByRole("button", { name: "Thử lại" }));
    expect(invoke.mock.calls.filter(([c]) => c === "update_install")).toHaveLength(2);
  });
});

describe("UpdateBanner / UpdateGate toasts (SPEC-025)", () => {
  it("AC-025-27: a failed install is a toast with Thử lại; the mandatory gate keeps its own line", async () => {
    setView({
      status: "available",
      latest: "0.3.1",
      download_url: "https://github.com/nihs-labs/flash-trans-ai/releases",
    });
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "network", message: "offline" };
    });
    render(Toaster);
    render(UpdateBanner);
    await fireEvent.click(
      within(screen.getByTestId("update-banner")).getByRole("button", { name: "Cập nhật" }),
    );
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("Không kết nối được máy chủ cập nhật");
    expect(within(screen.getByTestId("update-banner")).queryByRole("alert")).toBeNull();
    await fireEvent.click(within(t).getByRole("button", { name: "Thử lại" }));
    await waitFor(() => expect(invoke.mock.calls.filter(([c]) => c === "update_install")).toHaveLength(2));
  });

  it("AC-025-27: UpdateGate (required update) shows the install error in place, not as a toast", async () => {
    setView({ status: "required", latest: "2.0.0", min_supported: "2.0.0" });
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "update_install") throw { code: "network", message: "offline" };
    });
    render(Toaster);
    render(UpdateGate);
    await fireEvent.click(
      within(screen.getByTestId("update-gate")).getByRole("button", { name: /Cập nhật/ }),
    );
    await waitFor(() => expect(update.installError).not.toBeNull());
    expect(screen.getByTestId("update-gate")).toHaveTextContent("Không kết nối được máy chủ cập nhật");
    expect(screen.queryByTestId("toast")).toBeNull();
  });
});
