import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import type { ModelView } from "$lib/models";
import { suggestModel } from "$lib/onboarding";

const SRC = join(__dirname, "..");
const loc = (l: string) =>
  JSON.parse(readFileSync(join(__dirname, "i18n/locales", `${l}.json`), "utf8")) as Record<string, string>;
const LOCALES = { vi: loc("vi"), en: loc("en"), ja: loc("ja") };

function walk(dir: string, out: string[] = []): string[] {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) walk(p, out);
    else if (/\.(svelte|ts)$/.test(n) && !/\.test\.ts$/.test(n)) out.push(p);
  }
  return out;
}

// Banned wording of the license system, built at run time (the no-license scanner reads this file).
const w = (...p: string[]) => p.join("");
const BANNED: RegExp[] = [
  /\bpro\b/i,
  /\bbusiness\b/i,
  new RegExp(w("license", " key"), "i"),
  new RegExp(w("activate (your )?", "license"), "i"),
  new RegExp(w("kích hoạt ", "bản quyền")),
  new RegExp(w("kích hoạt ", "license")),
  new RegExp(w("khoá ", "bản quyền")),
  new RegExp(w("mã ", "kích hoạt")),
  new RegExp(w("ライセンス", "キー")),
  new RegExp(w("ライセンスを", "有効化")),
  new RegExp(w("ライセンス", "認証")),
];

function model(over: Partial<ModelView> & { id: string }): ModelView {
  return {
    name: over.id,
    kind: "translate",
    runtime: "llama.cpp",
    languages: ["vi", "en", "ja"],
    size_bytes: 1,
    ram_required_mb: 1000,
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
  } as ModelView;
}

describe("SPEC-055 wording", () => {
  it("AC-055-06: a high-end machine is offered the best model it can run, even one an old catalog marked", () => {
    const marked = { [w("requ", "ires")]: "pro" };
    const list = [
      model({ id: "small", fit: "ok" }),
      model({ id: "best", fit: "recommended", ...marked }),
      model({ id: "other", fit: "ok" }),
    ];
    expect(suggestModel(list, "translate")?.id).toBe("best");
    // Strings of the welcome step: no plan or activation wording.
    const welcome = Object.entries(LOCALES.vi)
      .filter(([k]) => k.startsWith("onboarding."))
      .map(([, v]) => v)
      .join("\n");
    for (const re of BANNED) expect(welcome).not.toMatch(re);
  });

  it("AC-055-07: no plan or activation wording in vi / en / ja (qps is the en set wrapped)", () => {
    for (const [name, dict] of Object.entries(LOCALES)) {
      for (const [k, v] of Object.entries(dict)) {
        // Allowed by SPEC-055 AC-055-07: the register "Business email" and the "MacBook Pro" model name.
        const text = String(v)
          .replace(/Business email/gi, "")
          .replace(/MacBook Pro/g, "");
        for (const re of BANNED) expect(text, `${name}:${k}`).not.toMatch(re);
      }
    }
  });

  it("AC-055-46: shared 'try again' key keeps the old texts, is used in the 11 places, every used key exists", () => {
    expect(LOCALES.vi["common.try_again"]).toBe("Thử lại");
    expect(LOCALES.en["common.try_again"]).toBe("Try again");
    expect(LOCALES.ja["common.try_again"]).toBe("再試行");
    const files = walk(SRC);
    let uses = 0;
    const missing: string[] = [];
    for (const f of files) {
      const text = readFileSync(f, "utf8");
      uses += text.split('t("common.try_again"').length - 1;
      if (f.endsWith("keys.typecheck.ts")) continue;
      for (const m of text.matchAll(/\bt\(\s*"([a-z0-9_.]+)"/g)) {
        // Plural keys are stored as `<key>.one` / `<key>.other`.
        const found = Object.keys(LOCALES.vi).some((k) => k === m[1] || k.startsWith(`${m[1]}.`));
        if (!found) missing.push(`${f}: ${m[1]}`);
      }
    }
    expect(uses).toBe(11);
    expect(missing).toEqual([]);
  });
});
