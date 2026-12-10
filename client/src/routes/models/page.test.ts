import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelState, ModelView } from "$lib/models";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));

import Page from "./+page.svelte";
import Toaster from "$lib/components/Toaster.svelte";
import { toast } from "$lib/toast.svelte";

const MB = 1024 * 1024;

function model(over: Partial<ModelView> & { id: string }): ModelView {
  return {
    name: `Model ${over.id}`,
    kind: "translate",
    runtime: "llama.cpp",
    languages: ["vi", "en", "ja"],
    size_bytes: 100 * MB,
    ram_required_mb: 2000,
    license: "Apache-2.0",
    commercial_use: true,
    description: "",
    fit: "ok",
    status: "active",
    replaced_by: null,
    state: { status: "not_installed" },
    active: false,
    state_version: 1,
    ...over,
  };
}

let machine = { ram_mb: 3891, tier: "lite" };

/** `models_list` returns `list`; every other command resolves (or uses `overrides`). */
function backend(list: ModelView[], overrides: Record<string, () => Promise<unknown>> = {}) {
  invoke.mockImplementation(async (cmd: string) => {
    if (overrides[cmd]) return overrides[cmd]();
    if (cmd === "models_list") return { machine, models: list };
    return undefined;
  });
}

const card = (id: string) => {
  const el = document.querySelector<HTMLElement>(`[data-model-id="${id}"]`);
  if (!el) throw new Error(`no card ${id}`);
  return within(el);
};

async function renderPage(list: ModelView[], overrides = {}) {
  backend(list, overrides);
  render(Toaster);
  render(Page);
  await screen.findAllByTestId("model-card");
}

beforeEach(() => {
  machine = { ram_mb: 3891, tier: "lite" };
  toast.reset();
  invoke.mockReset();
});

describe("Thư viện", () => {
  it("AC-026-09: insufficient RAM shows 'Không đủ RAM' and blocks the download", async () => {
    await renderPage([
      model({
        id: "big",
        fit: "insufficient_ram",
        blocked_reasons: [{ code: "ram", required_mb: 4500, available_mb: 3891 }],
      }),
    ]);

    expect(card("big").getByText("Không đủ RAM")).toBeInTheDocument();
    expect(screen.queryByText("Không khuyến nghị cho máy này")).toBeNull();
    const btn = card("big").getByRole("button", { name: /Tải về/ });
    expect(btn).toBeDisabled();
    expect(btn).toHaveAttribute("aria-disabled", "true");
  });

  it("AC-006-04: shows 'recommended' badge", async () => {
    await renderPage([model({ id: "rec", fit: "recommended" }), model({ id: "plain" })]);

    expect(card("rec").getByText("Đề xuất")).toBeInTheDocument();
    expect(card("plain").queryByText("Đề xuất")).toBeNull();
  });

  it("AC-006-05: filters by OCR / translate / installed", async () => {
    await renderPage([
      model({ id: "ocr1", kind: "ocr" }),
      model({ id: "tr1", kind: "translate" }),
      model({ id: "tr2", kind: "translate", state: { status: "installed" } }),
    ]);
    const ids = () => screen.getAllByTestId("model-card").map((c) => c.dataset.modelId);

    expect(ids()).toEqual(["ocr1", "tr1", "tr2"]);
    await fireEvent.click(screen.getByRole("button", { name: "OCR" }));
    expect(ids()).toEqual(["ocr1"]);
    await fireEvent.click(screen.getByRole("button", { name: "Dịch" }));
    expect(ids()).toEqual(["tr1", "tr2"]);
    await fireEvent.click(screen.getByRole("button", { name: "Đã tải" }));
    expect(ids()).toEqual(["tr2"]);
  });

  it("AC-006-06: non-commercial models show license and badge", async () => {
    await renderPage([
      model({ id: "nc", license: "CC-BY-NC-4.0", commercial_use: false }),
      model({ id: "ok" }),
    ]);

    expect(card("nc").getByText(/CC-BY-NC-4.0/)).toBeInTheDocument();
    expect(card("nc").getByText("Phi thương mại")).toBeInTheDocument();
    expect(card("ok").queryByText("Phi thương mại")).toBeNull();
  });

  it("AC-006-08: progress events update bar, percent, speed and ETA", async () => {
    await renderPage([model({ id: "m", size_bytes: 100 * MB, state: { status: "queued" } })]);

    handlers["model://state"]({
      payload: {
        id: "m",
        version: 2,
        state: { status: "downloading", downloaded_bytes: 0, total_bytes: 100 * MB },
      },
    });
    handlers["model://progress"]({
      payload: { id: "m", downloaded_bytes: 25 * MB, total_bytes: 100 * MB, bytes_per_sec: 5 * MB },
    });

    const progress = await card("m").findByTestId("progress");
    expect(within(progress).getByRole("progressbar")).toHaveAttribute("aria-valuenow", "25");
    expect(progress).toHaveTextContent("25.0%");
    expect(progress).toHaveTextContent("5.0 MB/s");
    expect(progress).toHaveTextContent("còn 15 giây"); // 75MB / 5MB/s
    expect(card("m").getByRole("button", { name: "Tạm dừng" })).toBeInTheDocument();
  });

  it("AC-006-10: insufficient disk error shows the missing space", async () => {
    await renderPage([model({ id: "m" })], {
      model_download: () =>
        Promise.reject({ code: "insufficient_disk", needed: 300 * MB, available: 100 * MB }),
    });

    await fireEvent.click(card("m").getByRole("button", { name: /Tải về/ }));

    expect(await screen.findByRole("alert")).toHaveTextContent("còn thiếu 200.0 MB");
  });

  it("AC-006-11: failed download shows the error and a retry button", async () => {
    const failed: ModelState = { status: "failed", error: { code: "checksum_mismatch", file: "model.gguf" } };
    await renderPage([model({ id: "m", state: failed })]);

    expect(card("m").getByText(/sai checksum: model.gguf/)).toBeInTheDocument();
    await fireEvent.click(card("m").getByRole("button", { name: "Thử lại" }));
    expect(invoke).toHaveBeenCalledWith("model_resume", { id: "m" });
  });

  it("AC-006-21: delete asks for confirmation with name and freed space", async () => {
    await renderPage([
      model({ id: "m", name: "Qwen Test", size_bytes: 1536 * MB, state: { status: "installed" } }),
    ]);

    await fireEvent.click(card("m").getByRole("button", { name: "Xoá" }));
    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveTextContent("Qwen Test");
    expect(dialog).toHaveTextContent("1.5 GB");

    await fireEvent.click(within(dialog).getByRole("button", { name: "Huỷ" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(invoke).not.toHaveBeenCalledWith("model_delete", expect.anything());

    await fireEvent.click(card("m").getByRole("button", { name: "Xoá" }));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Xoá" }));
    expect(invoke).toHaveBeenCalledWith("model_delete", { id: "m" });
  });

  it("AC-006-23: active model is labelled and others can be activated", async () => {
    await renderPage([
      model({ id: "a", state: { status: "installed" }, active: true }),
      model({ id: "b", state: { status: "installed" } }),
    ]);

    expect(card("a").getByText("Đang dùng")).toBeInTheDocument();
    expect(card("a").queryByRole("button", { name: "Dùng model này" })).toBeNull();
    await fireEvent.click(card("b").getByRole("button", { name: "Dùng model này" }));
    expect(invoke).toHaveBeenCalledWith("model_set_active", { kind: "translate", id: "b" });
  });

  it("AC-006-24: prompts to download when a kind has no active model", async () => {
    await renderPage([model({ id: "t", kind: "translate", state: { status: "installed" }, active: true })]);

    await waitFor(() => expect(screen.getByTestId("missing-ocr")).toBeInTheDocument());
    expect(screen.getByTestId("missing-ocr")).toHaveTextContent("Chưa có model OCR — hãy tải ở Thư viện");
    expect(screen.queryByTestId("missing-translate")).toBeNull();
  });

  it("AC-006-26: broken model offers re-download and delete", async () => {
    await renderPage([model({ id: "m", state: { status: "broken" } })]);

    expect(card("m").getByRole("button", { name: "Xoá" })).toBeInTheDocument();
    await fireEvent.click(card("m").getByRole("button", { name: "Tải lại" }));
    expect(invoke).toHaveBeenCalledWith("model_download", { id: "m" });
  });

  describe("AC-006-29: event ordering", () => {
    const downloading: ModelState = {
      status: "downloading",
      downloaded_bytes: 10 * MB,
      total_bytes: 100 * MB,
    };
    const paused: ModelState = { status: "paused", downloaded_bytes: 10 * MB, total_bytes: 100 * MB };

    it("AC-006-29: a stale list response does not overwrite a newer state event", async () => {
      await renderPage([model({ id: "m", state: downloading, state_version: 5 })]);

      handlers["model://state"]({ payload: { id: "m", version: 6, state: paused } });
      expect(await card("m").findByRole("button", { name: "Tiếp tục" })).toBeInTheDocument();

      // Clicking an action triggers a refresh; the backend still returns version 5.
      await fireEvent.click(card("m").getByRole("button", { name: "Huỷ" }));
      // list, cancel, list (the data-status card's own `content_status` call is not counted)
      await waitFor(() => expect(invoke.mock.calls.filter((c) => c[0] !== "content_status")).toHaveLength(3));
      expect(card("m").getByRole("button", { name: "Tiếp tục" })).toBeInTheDocument();
      expect(card("m").queryByRole("button", { name: "Tạm dừng" })).toBeNull();
    });

    it("AC-006-29: older state events are ignored", async () => {
      await renderPage([model({ id: "m", state: paused, state_version: 6 })]);

      handlers["model://state"]({ payload: { id: "m", version: 4, state: downloading } });

      expect(card("m").getByRole("button", { name: "Tiếp tục" })).toBeInTheDocument();
    });

    it("AC-006-29: late progress does not revive a paused download", async () => {
      await renderPage([model({ id: "m", state: paused, state_version: 6 })]);

      handlers["model://progress"]({
        payload: { id: "m", downloaded_bytes: 20 * MB, total_bytes: 100 * MB, bytes_per_sec: MB },
      });

      expect(card("m").getByRole("button", { name: "Tiếp tục" })).toBeInTheDocument();
      expect(card("m").getByRole("progressbar")).toHaveAttribute("aria-valuenow", "10");
    });
  });

  it("AC-006-26: deleted-file models show as broken (UI)", async () => {
    await renderPage([model({ id: "m", state: { status: "broken" } })]);
    expect(card("m").getByText("File model bị thiếu hoặc hỏng.")).toBeInTheDocument();
  });

  describe("SPEC-017", () => {
    it("AC-017-17: shows when downloading from a fallback source", async () => {
      await renderPage([
        model({ id: "m", state: { status: "downloading", downloaded_bytes: 0, total_bytes: 100 * MB } }),
      ]);
      const progress = (id: string, source_index: number) =>
        handlers["model://progress"]({
          payload: { id, downloaded_bytes: MB, total_bytes: 100 * MB, bytes_per_sec: MB, source_index },
        });
      progress("m", 0);
      await card("m").findByTestId("progress");
      expect(card("m").queryByTestId("fallback")).toBeNull();
      progress("m", 1);
      expect(await card("m").findByText("Đang tải từ nguồn dự phòng")).toBeInTheDocument();
      // A new download starts on the primary source again.
      handlers["model://state"]({
        payload: {
          id: "m",
          version: 5,
          state: { status: "paused", downloaded_bytes: MB, total_bytes: 100 * MB },
        },
      });
      handlers["model://state"]({
        payload: {
          id: "m",
          version: 6,
          state: { status: "downloading", downloaded_bytes: MB, total_bytes: 100 * MB },
        },
      });
      await waitFor(() => expect(card("m").queryByTestId("fallback")).toBeNull());
    });

    it("AC-017-18: deprecated models name their replacement and can still be downloaded", async () => {
      await renderPage([
        model({ id: "old", status: "deprecated", replaced_by: "new" }),
        model({ id: "new", name: "Model Mới" }),
      ]);
      expect(card("old").getByTestId("deprecated")).toHaveTextContent("Có bản mới: Model Mới");
      expect(card("old").getByRole("button", { name: /Tải về/ })).toBeInTheDocument();
      expect(card("new").queryByTestId("deprecated")).toBeNull();
    });

    it("AC-017-19: retired models cannot be downloaded or resumed, only cancelled or used", async () => {
      await renderPage([
        model({
          id: "partial",
          status: "retired",
          state: { status: "paused", downloaded_bytes: MB, total_bytes: 100 * MB },
        }),
        model({ id: "failed", status: "retired", state: { status: "failed", error: { code: "retired" } } }),
        model({ id: "kept", status: "retired", state: { status: "installed" } }),
        model({ id: "broken", status: "retired", state: { status: "broken" } }),
      ]);
      expect(card("partial").getByTestId("retired")).toHaveTextContent("Ngừng phát hành");
      expect(card("partial").queryByRole("button", { name: "Tiếp tục" })).toBeNull();
      expect(card("partial").getByRole("button", { name: "Huỷ" })).toBeInTheDocument();
      expect(card("failed").queryByRole("button", { name: /Thử lại/ })).toBeNull();
      expect(card("failed").getByText(/ngừng phát hành/)).toBeInTheDocument();
      expect(card("kept").getByRole("button", { name: /Dùng model này/ })).toBeInTheDocument();
      expect(card("kept").getByRole("button", { name: /Xoá/ })).toBeInTheDocument();
      expect(card("broken").queryByRole("button", { name: /Tải lại/ })).toBeNull();
      expect(card("broken").getByRole("button", { name: /Xoá/ })).toBeInTheDocument();
    });

    it("AC-017-11: reloads the list when the catalog changes", async () => {
      await renderPage([model({ id: "a" })]);
      backend([model({ id: "a" }), model({ id: "b" })]);
      handlers["model://catalog"]({ payload: null });
      await waitFor(() => expect(document.querySelector('[data-model-id="b"]')).not.toBeNull());
    });
  });
});

describe("Thư viện toasts (SPEC-025)", () => {
  const downloading: ModelState = { status: "downloading", downloaded_bytes: 10 * MB, total_bytes: 100 * MB };

  it("AC-025-25: a failed action shows the message in a toast; download failure offers Thử lại", async () => {
    let fail = true;
    await renderPage([model({ id: "m" })], {
      model_download: () =>
        fail ? Promise.reject({ code: "network", message: "timeout" }) : Promise.resolve(undefined),
    });
    await fireEvent.click(card("m").getByRole("button", { name: /Tải về/ }));
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("Lỗi mạng: timeout");
    fail = false;
    await fireEvent.click(within(t).getByRole("button", { name: "Thử lại" }));
    await waitFor(() => expect(invoke.mock.calls.filter((c) => c[0] === "model_download")).toHaveLength(2));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("AC-025-25: a delete failure is a toast without retry", async () => {
    await renderPage([model({ id: "m", state: { status: "installed" } })], {
      model_delete: () => Promise.reject({ code: "io", message: "denied" }),
    });
    await fireEvent.click(card("m").getByRole("button", { name: "Xoá" }));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Xoá" }));
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("Lỗi đọc/ghi file: denied");
    expect(within(t).queryByTestId("toast-action")).toBeNull();
  });

  it("AC-025-25: a failed-state event raises an error toast with Thử lại", async () => {
    await renderPage([model({ id: "m", state: downloading })]);
    handlers["model://state"]({
      payload: {
        id: "m",
        version: 9,
        state: { status: "failed", error: { code: "checksum_mismatch", file: "m.gguf" } },
      },
    });
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("sai checksum: m.gguf");
    expect(within(t).getByRole("button", { name: "Thử lại" })).toBeInTheDocument();
  });

  it("AC-025-26: a finished download shows 'Đã tải xong <tên>'", async () => {
    await renderPage([model({ id: "m", name: "Qwen Test", state: downloading })]);
    handlers["model://state"]({ payload: { id: "m", version: 9, state: { status: "installed" } } });
    const t = await screen.findByTestId("toast");
    expect(t).toHaveTextContent("Đã tải xong Qwen Test");
  });

  it("AC-025-26: a model that was already installed does not raise a success toast", async () => {
    await renderPage([model({ id: "m", state: { status: "installed" } })]);
    handlers["model://state"]({ payload: { id: "m", version: 9, state: { status: "installed" } } });
    await new Promise((r) => setTimeout(r, 10));
    expect(screen.queryByTestId("toast")).toBeNull();
  });

  it("AC-026-02: shows the machine line with RAM in GB and the tier name", async () => {
    await renderPage([model({ id: "a" })]);
    expect(screen.getByTestId("machine-line")).toHaveTextContent("Máy của bạn: 3,8 GB RAM · hạng Lite");
  });

  it("AC-026-10: recommended shows 'Đề xuất'", async () => {
    await renderPage([model({ id: "r", fit: "recommended" })]);
    expect(card("r").getByText("Đề xuất")).toBeInTheDocument();
  });

  it("AC-026-11: may_be_slow shows 'Có thể chậm' with reasons and still allows download", async () => {
    await renderPage([
      model({
        id: "s",
        fit: "may_be_slow",
        slow_reasons: [
          { code: "no_cpu_feature", feature: "AVX2" },
          { code: "few_cores", cores: 2 },
          { code: "tier", machine: "lite", model: "standard" },
        ],
      }),
    ]);
    const c = card("s");
    expect(c.getByText("Có thể chậm")).toBeInTheDocument();
    expect(c.getByTestId("slow-reasons")).toHaveTextContent("CPU không có AVX2");
    expect(c.getByTestId("slow-reasons")).toHaveTextContent("CPU chỉ có 2 nhân");
    const btn = c.getByRole("button", { name: /Tải về/ });
    expect(btn).not.toBeDisabled();
    await fireEvent.click(btn);
    expect(invoke).toHaveBeenCalledWith("model_download", { id: "s" });
  });

  it("AC-026-12: a may_be_slow model due to RAM share keeps the download enabled", async () => {
    await renderPage([
      model({
        id: "s",
        fit: "may_be_slow",
        slow_reasons: [{ code: "ram", required_mb: 5200, total_mb: 8192 }],
      }),
    ]);
    expect(card("s").getByRole("button", { name: /Tải về/ })).toBeEnabled();
  });

  it("AC-026-13: ok shows no fit label", async () => {
    await renderPage([model({ id: "o", fit: "ok" })]);
    const c = card("o");
    for (const t of ["Đề xuất", "Có thể chậm", "Không đủ RAM"]) expect(c.queryByText(t)).toBeNull();
  });

  it("AC-026-14: unevaluated translation models show 'Chưa đo hiệu năng'", async () => {
    await renderPage([
      model({ id: "u", evaluated: false }),
      model({ id: "e", evaluated: true }),
      model({ id: "ocr", kind: "ocr", evaluated: false }),
    ]);
    expect(card("u").getByText("Chưa đo hiệu năng")).toBeInTheDocument();
    expect(card("u").queryByText("Đề xuất")).toBeNull();
    expect(card("e").queryByText("Chưa đo hiệu năng")).toBeNull();
    expect(card("ocr").queryByText("Chưa đo hiệu năng")).toBeNull();
  });

  it("AC-026-08: an installed model that needs a newer app is labelled and cannot be activated", async () => {
    await renderPage([model({ id: "n", state: { status: "installed" }, needs_app_update: true })]);
    expect(card("n").getByText("Cần cập nhật app")).toBeInTheDocument();
    expect(card("n").getByRole("button", { name: /Dùng model này/ })).toBeDisabled();
  });

  it("AC-026-15: the 'Hợp với máy này' filter keeps recommended and ok only", async () => {
    await renderPage([
      model({ id: "rec", fit: "recommended" }),
      model({ id: "ok", fit: "ok" }),
      model({ id: "slow", fit: "may_be_slow" }),
      model({ id: "no", fit: "insufficient_ram" }),
    ]);
    await fireEvent.click(screen.getByRole("button", { name: "Hợp với máy này" }));
    expect(screen.getAllByTestId("model-card").map((c) => c.dataset.modelId)).toEqual(["rec", "ok"]);
  });

  it("AC-026-35: blocked download shows one reason per line, in the given formats", async () => {
    await renderPage([
      model({
        id: "b",
        blocked_reasons: [
          { code: "ram", required_mb: 4506, available_mb: 3891 },
          { code: "disk", needed_bytes: 2000 * MB + 5, available_bytes: 766 * MB },
          { code: "cpu_feature", feature: "AVX2" },
          { code: "arch", arch: "x86_64" },
        ],
      }),
    ]);
    const c = card("b");
    const btn = c.getByRole("button", { name: /Tải về/ });
    expect(btn).toBeDisabled();
    expect(btn).toHaveAttribute("aria-disabled", "true");
    const lines = within(c.getByTestId("blocked-reasons"))
      .getAllByRole("listitem")
      .map((li) => li.textContent);
    expect(lines).toEqual([
      "Cần 4,4 GB RAM, máy có 3,8 GB",
      "Cần thêm 1 235 MB dung lượng trống",
      "CPU không hỗ trợ AVX2 mà model cần",
      "Model chưa hỗ trợ máy x86_64",
    ]);
    await fireEvent.click(btn);
    expect(invoke).not.toHaveBeenCalledWith("model_download", expect.anything());
  });

  it("AC-026-37: a model blocked only by disk shows the disk reason before clicking", async () => {
    await renderPage([
      model({ id: "d", blocked_reasons: [{ code: "disk", needed_bytes: 1234 * MB, available_bytes: 0 }] }),
    ]);
    expect(card("d").getByTestId("blocked-reasons")).toHaveTextContent("Cần thêm 1 234 MB dung lượng trống");
    expect(card("d").getByRole("button", { name: /Tải về/ })).toBeDisabled();
  });

  it("AC-026-38: an installed blocked model has 'Dùng model này' disabled with reasons", async () => {
    await renderPage([
      model({
        id: "i",
        state: { status: "installed" },
        blocked_reasons: [
          { code: "ram", required_mb: 4506, available_mb: 3891 },
          { code: "disk", needed_bytes: 5, available_bytes: 1 },
        ],
      }),
    ]);
    const btn = card("i").getByRole("button", { name: /Dùng model này/ });
    expect(btn).toBeDisabled();
    expect(btn).toHaveAttribute("aria-disabled", "true");
    const lines = within(card("i").getByTestId("blocked-reasons")).getAllByRole("listitem");
    expect(lines).toHaveLength(1);
    expect(lines[0]).toHaveTextContent("Cần 4,4 GB RAM, máy có 3,8 GB");
  });

  it("AC-026-39: warns when the model in use is blocked, with a button to the store", async () => {
    await renderPage([
      model({
        id: "a",
        name: "Qwen lớn",
        active: true,
        state: { status: "installed" },
        blocked_reasons: [{ code: "ram", required_mb: 9000, available_mb: 3891 }],
      }),
      model({ id: "b", active: true, kind: "ocr", state: { status: "installed" } }),
    ]);
    const warn = screen.getByTestId("active-blocked");
    expect(warn).toHaveTextContent(
      "Máy hiện không đủ cấu hình cho Qwen lớn — có thể chạy rất chậm hoặc lỗi. Hãy chọn model khác",
    );
    expect(within(warn).getByRole("link", { name: "Mở Thư viện" })).toHaveAttribute("href", "/models");
    expect(screen.getAllByTestId("active-blocked")).toHaveLength(1);
  });

  it("AC-026-43: a state event reloads the list so the disk reason follows free space", async () => {
    const blockedDisk = model({
      id: "d",
      blocked_reasons: [{ code: "disk", needed_bytes: 10 * MB, available_bytes: 0 }],
    });
    await renderPage([blockedDisk, model({ id: "x", state: { status: "installed" } })]);
    expect(card("d").getByRole("button", { name: /Tải về/ })).toBeDisabled();

    backend([model({ id: "d" }), model({ id: "x" })]);
    handlers["model://state"]({ payload: { id: "x", version: 5, state: { status: "not_installed" } } });
    await waitFor(() => expect(card("d").getByRole("button", { name: /Tải về/ })).toBeEnabled());
    // Not-installed -> installed again with less space.
    backend([blockedDisk, model({ id: "x", state: { status: "installed" } })]);
    handlers["model://state"]({ payload: { id: "x", version: 6, state: { status: "installed" } } });
    await waitFor(() => expect(card("d").getByRole("button", { name: /Tải về/ })).toBeDisabled());
  });

  it("AC-026-45: no 'Vẫn tải' button for any blocked model", async () => {
    await renderPage([
      model({ id: "b", fit: "insufficient_ram", blocked_reasons: [{ code: "arch", arch: "arm" }] }),
    ]);
    expect(screen.queryByRole("button", { name: /Vẫn tải/i })).toBeNull();
    expect(screen.queryByText(/Vẫn tải/i)).toBeNull();
    for (const b of screen.getAllByRole("button")) {
      if (/Tải/.test(b.textContent ?? "")) expect(b).toBeDisabled();
    }
  });

  it("AC-026-52: a catalog event with a new policy updates labels and buttons", async () => {
    await renderPage([model({ id: "m", fit: "ok" })]);
    expect(card("m").getByRole("button", { name: /Tải về/ })).toBeEnabled();
    backend([
      model({
        id: "m",
        fit: "insufficient_ram",
        blocked_reasons: [{ code: "ram", required_mb: 4000, available_mb: 3891 }],
      }),
    ]);
    handlers["model://catalog"]({ payload: null });
    await waitFor(() => expect(card("m").getByText("Không đủ RAM")).toBeInTheDocument());
    expect(card("m").getByRole("button", { name: /Tải về/ })).toBeDisabled();
  });

  it("AC-026-35: rejected hardware errors have readable messages", async () => {
    const { errorMessage } = await import("$lib/models");
    expect(
      errorMessage({
        code: "hardware_insufficient",
        id: "m",
        reasons: [{ code: "ram", required_mb: 4506, available_mb: 3891 }],
      }),
    ).toContain("Cần 4,4 GB RAM");
    expect(errorMessage({ code: "app_too_old", id: "m" })).toContain("cập nhật");
  });
});
