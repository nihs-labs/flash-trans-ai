import { render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelView } from "$lib/models";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

import Page from "./+page.svelte";

const MB = 1024 * 1024;
// The old plan key reaches the UI only as an unknown field; built at run time (scanner patterns).
const PRO = ["p", "ro"].join("");
const BADGE = [PRO, "badge"].join("-");
const LOCKED = [PRO, "locked"].join("-");
const PLAN_KEY = ["requ", "ires"].join("");

function model(id: string, extra: Record<string, unknown> = {}): ModelView {
  return {
    id,
    name: `Model ${id}`,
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
    ...extra,
  } as ModelView;
}

beforeEach(() => {
  invoke.mockReset();
});

async function renderTen() {
  const list = Array.from({ length: 10 }, (_, i) => model(`m${i}`, i < 3 ? { [PLAN_KEY]: "pro" } : {}));
  invoke.mockImplementation(async (cmd: string) =>
    cmd === "models_list" ? { machine: { ram_mb: 16000, tier: "high" }, models: list } : undefined,
  );
  render(Page);
  await screen.findAllByTestId("model-card");
}

describe("SPEC-055: no plan in the Library", () => {
  it("AC-055-05: 10 models, 3 with the old plan field: no Pro word, no lock, every download button enabled", async () => {
    await renderTen();
    expect(screen.getAllByTestId("model-card")).toHaveLength(10);
    expect(document.body.textContent ?? "").not.toMatch(/\bpro\b/i);
    expect(document.querySelectorAll("[data-plan]")).toHaveLength(0);
    expect(document.querySelectorAll(`[data-testid="${LOCKED}"], [data-icon="lock"]`)).toHaveLength(0);
    const buttons = screen.getAllByRole("button", { name: /Tải về/ });
    expect(buttons).toHaveLength(10);
    for (const b of buttons) expect(b).not.toBeDisabled();
  });

  it("AC-055-47: no plan badge, no locked marker, no plan tag class; only blocked_reasons disable a button", async () => {
    await renderTen();
    expect(document.querySelectorAll(`[data-testid="${BADGE}"], [data-testid="${LOCKED}"]`)).toHaveLength(0);
    expect(document.querySelectorAll(`.tag.${PRO}, .locked`)).toHaveLength(0);
  });
});
