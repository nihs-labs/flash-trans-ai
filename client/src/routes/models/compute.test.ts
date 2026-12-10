import { cleanup, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelView } from "$lib/models";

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
import { pipeline } from "$lib/pipeline.svelte";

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
    state: { status: "installed" },
    active: false,
    state_version: 1,
    ...over,
  };
}

const card = (id: string) => {
  const el = document.querySelector<HTMLElement>(`[data-model-id="${id}"]`);
  if (!el) throw new Error(`no card ${id}`);
  return within(el);
};

beforeEach(() => {
  invoke.mockReset();
  for (const k of Object.keys(handlers)) delete handlers[k];
  invoke.mockImplementation(async (cmd: string) =>
    cmd === "models_list"
      ? {
          machine: { ram_mb: 16000, tier: "standard" },
          models: [model({ id: "in-use", active: true }), model({ id: "other" })],
        }
      : undefined,
  );
});
afterEach(() => {
  cleanup();
  pipeline.handle.onModel({ state: "unloaded" });
});

describe("Thư viện › Đang chạy trên", () => {
  it("AC-044-45: the model in use says where it runs while the process is ready, nobody else does", async () => {
    render(Page);
    await screen.findAllByTestId("model-card");
    expect(card("in-use").queryByTestId("running-on")).toBeNull();
    pipeline.handle.onModel({
      state: "ready",
      device: {
        kind: "gpu",
        backend: "metal",
        name: "Apple M1",
        gpu_layers: 33,
        total_layers: 33,
        threads: 7,
      },
    });
    await waitFor(() =>
      expect(card("in-use").getByTestId("running-on")).toHaveTextContent(
        "Đang chạy trên: GPU · Apple M1 (Metal)",
      ),
    );
    expect(card("other").queryByTestId("running-on")).toBeNull();
    // The process is freed: the line goes.
    pipeline.handle.onModel({ state: "unloaded" });
    await waitFor(() => expect(card("in-use").queryByTestId("running-on")).toBeNull());
  });
});
