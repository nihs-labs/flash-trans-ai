// SPEC-045 §4.6 — the Library: capabilities, the explanation-model picker and the filter.
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MachineInfo, ModelView } from "$lib/models";
import type { ExplainSupport } from "$lib/explainer.svelte";

const invoke = vi.fn();
const handlers: Record<string, ((e: { payload: unknown }) => void)[]> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    (handlers[name] ??= []).push(cb);
    return Promise.resolve(() => {});
  },
}));

import Page from "./+page.svelte";
import { __resetExplainer } from "$lib/explainer.svelte";
import { suggestExplainer, explainerOffer } from "$lib/onboarding";
import { setLocale } from "$lib/i18n/index.svelte";

const MB = 1024 * 1024;
const GB = 1024 * MB;

function model(over: Partial<ModelView> & { id: string }): ModelView {
  return {
    name: `Model ${over.id}`,
    kind: "translate",
    runtime: "llama.cpp",
    languages: ["vi", "en", "ja"],
    size_bytes: 1100 * MB,
    ram_required_mb: 2000,
    license: "Apache-2.0",
    commercial_use: true,
    description: "",
    fit: "ok",
    status: "active",
    replaced_by: null,
    state: { status: "installed" },
    active: false,
    state_version: 1,
    capabilities: ["translate", "explain"],
    ...over,
  };
}

const HY = model({
  id: "hy",
  name: "Hy-MT2 1.8B",
  capabilities: ["translate"],
  active: true,
  ram_required_mb: 1800,
});
const QW = model({ id: "qw", name: "Qwen3 1.7B", ram_required_mb: 2600, explain_recommended: true });
const QW_NEW = model({ ...QW, state: { status: "not_installed" } });

let machine: MachineInfo = { ram_mb: 8192, tier: "lite", ram_headroom_mb: 1024 };
let support: ExplainSupport | undefined;

function backend(list: ModelView[]) {
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "models_list") return { machine, models: list };
    if (cmd === "explain_support") return support;
    return undefined;
  });
}

async function renderPage(list: ModelView[], url = "/models") {
  window.history.replaceState({}, "", url);
  backend(list);
  render(Page);
  await screen.findAllByTestId("model-card");
}

const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);
const card = (id: string) => {
  const el = document.querySelector<HTMLElement>(`[data-model-id="${id}"]`);
  if (!el) throw new Error(`no card ${id}`);
  return within(el);
};

beforeEach(() => {
  invoke.mockReset();
  for (const k of Object.keys(handlers)) delete handlers[k];
  __resetExplainer();
  machine = { ram_mb: 8192, tier: "lite", ram_headroom_mb: 1024 };
  support = { available: true, model: "qw", model_name: "Qwen3 1.7B", mode: "concurrent", choice: "auto" };
  setLocale("vi");
});

describe("SPEC-045 Library", () => {
  it("AC-045-47: cards show what a model can do and offer 'Dùng để giải thích'", async () => {
    await renderPage([HY, QW]);
    expect(card("hy").getByTestId("abilities")).toHaveTextContent("Dịch");
    expect(card("hy").getByTestId("abilities")).not.toHaveTextContent("Giải thích");
    expect(card("qw").getByTestId("abilities")).toHaveTextContent("Dịch · Giải thích");
    expect(card("hy").queryByTestId("use-explain")).toBeNull();
    // Qwen is the explanation model now: the button is disabled and says so.
    const inUse = card("qw").getByTestId("use-explain");
    expect(inUse).toBeDisabled();
    expect(inUse).toHaveTextContent("Đang dùng để giải thích");
  });

  it("AC-045-47: 'Dùng để giải thích' chooses that model once", async () => {
    support = { available: true, model: "hy2", mode: "concurrent", choice: "auto" };
    await renderPage([HY, QW]);
    const btn = card("qw").getByTestId("use-explain");
    expect(btn).toHaveTextContent("Dùng để giải thích");
    await fireEvent.click(btn);
    expect(calls("model_set_explainer")).toEqual([["model_set_explainer", { value: "qw" }]]);
  });

  it("AC-045-48: the header shows Dịch / Giải thích and the picker lists Tự động, Không dùng, then installed explainers", async () => {
    await renderPage([HY, QW, model({ id: "gone", state: { status: "not_installed" } })]);
    await waitFor(() =>
      expect(screen.getByTestId("explain-line")).toHaveTextContent(
        "Dịch: Hy-MT2 1.8B · Giải thích: Qwen3 1.7B",
      ),
    );
    const select = screen.getByRole("combobox", { name: "Model giải thích" });
    const options = [...select.querySelectorAll("option")].map((o) => o.textContent);
    expect(options).toEqual(["Tự động", "Không dùng", "Qwen3 1.7B"]);
    await fireEvent.change(select, { target: { value: "none" } });
    expect(calls("model_set_explainer")).toEqual([["model_set_explainer", { value: "none" }]]);
  });

  it("AC-045-48: the line names a shared model, none, or nothing yet", async () => {
    support = { available: true, model: "hy", mode: "shared", choice: "auto" };
    await renderPage([HY]);
    await waitFor(() =>
      expect(screen.getByTestId("explain-line")).toHaveTextContent("Dùng chung với model dịch"),
    );
  });

  it("AC-045-49: ?role=explain lists only models that explain, with the 'Đề xuất để giải thích' tag", async () => {
    await renderPage(
      [HY, QW, QW_NEW].filter((m, i, a) => a.findIndex((x) => x.id === m.id) === i),
      "/models?role=explain",
    );
    expect(screen.getAllByTestId("model-card").map((c) => c.dataset.modelId)).toEqual(["qw"]);
    expect(card("qw").getByTestId("explain-recommended")).toHaveTextContent("Đề xuất để giải thích");
  });

  it("AC-045-50: when the two models cannot run together the picker says the translation model is swapped", async () => {
    support = { available: true, model: "qw", mode: "swap", choice: "qw", translate_name: "Hy-MT2 1.8B" };
    machine = { ram_mb: 4096, tier: "tiny", ram_headroom_mb: 1024 };
    await renderPage([HY, QW]);
    await waitFor(() => expect(screen.getByTestId("explain-swap")).toBeInTheDocument());
    expect(screen.getByTestId("explain-swap")).toHaveTextContent(
      "Máy 4,0 GB RAM: không chạy cùng lúc được với Hy-MT2 1.8B. Khi giải thích, app tạm thay model dịch (nạp lại vài giây).",
    );
  });

  it("AC-045-50: no such line in concurrent or shared mode", async () => {
    await renderPage([HY, QW]);
    await waitFor(() => expect(screen.getByTestId("explain-line")).toBeInTheDocument());
    expect(screen.queryByTestId("explain-swap")).toBeNull();
  });
});

describe("SPEC-045 Library picker details", () => {
  it("AC-045-48: a chosen model that cannot run now stays in the list, and a failed choice puts the old value back", async () => {
    const stopped = model({
      id: "big",
      name: "Qwen3 30B",
      ram_required_mb: 23000,
      blocked_reasons: [{ code: "ram", required_mb: 24000, available_mb: 8192 }],
    });
    support = { available: false, reason: "blocked", model: "big", choice: "big" };
    await renderPage([HY, QW, stopped]);
    const select = (await screen.findByTestId("explain-select")) as HTMLSelectElement;
    await waitFor(() => expect(select.value).toBe("big"));
    expect([...select.options].map((o) => o.textContent)).toContain("Qwen3 30B");
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "model_set_explainer") throw { code: "hardware_insufficient" };
      if (cmd === "models_list") return { machine, models: [HY, QW, stopped] };
      return support;
    });
    await fireEvent.change(select, { target: { value: "none" } });
    await waitFor(() => expect(select.value).toBe("big"));
  });
});

describe("SPEC-045 first-run guide helpers", () => {
  const tiny: MachineInfo = {
    ram_mb: 4096,
    tier: "tiny",
    ram_headroom_mb: 1024,
    free_disk_bytes: 50 * GB,
    disk_margin_permille: 1100,
    disk_margin_mb: 200,
  };

  it("AC-045-51: a translate-only suggestion gets an explainer row, off when the pair must swap", () => {
    const e = suggestExplainer([HY, QW_NEW], HY);
    expect(e?.id).toBe("qw");
    const offer = explainerOffer(HY, QW_NEW, tiny);
    expect(offer.mode).toBe("swap");
    expect(offer.defaultOn).toBe(false);
    const roomy = explainerOffer(HY, QW_NEW, { ...tiny, ram_mb: 8192 });
    expect(roomy.mode).toBe("concurrent");
    expect(roomy.defaultOn).toBe(true);
  });

  it("AC-045-51: when the disk cannot hold both, the row is off and says how much is missing", () => {
    // 2 x 1100 MB x 1.1 + 200 MB = 2620 MB needed.
    const hyNew = { ...HY, state: { status: "not_installed" } } as ModelView;
    const cramped = explainerOffer(hyNew, QW_NEW, { ...tiny, ram_mb: 8192, free_disk_bytes: 2000 * MB });
    expect(cramped.defaultOn).toBe(false);
    expect(cramped.missingMb).toBe(620);
  });

  it("AC-045-51: a translation model already on disk adds nothing to the disk check", () => {
    // Only Qwen is downloaded: 1100 MB x 1.1 + 200 MB = 1410 MB.
    const roomy = explainerOffer(HY, QW_NEW, { ...tiny, ram_mb: 8192, free_disk_bytes: 1500 * MB });
    expect(roomy.missingMb).toBe(0);
    expect(roomy.defaultOn).toBe(true);
  });

  it("AC-045-52: a translation model that explains itself gets no second row", () => {
    expect(suggestExplainer([QW, QW_NEW], QW)).toBeNull();
  });
});
