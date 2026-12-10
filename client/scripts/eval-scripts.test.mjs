// @vitest-environment node
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  INPUT_FILES,
  REWRITE_RS,
  REPORT,
  SANDBOX_VALUES,
  THRESHOLDS_KEY,
  checkCatalogGate,
  checkExplainGate,
  checkRewriteGate,
  readRewriteModels,
  checkReport,
  hashInput,
} from "./check-eval-report.mjs";
import {
  CASES,
  REGISTERS,
  checkCases,
  jaOk,
  jsParser,
  langOk,
  main as rewriteMain,
  parseCases,
  registerOk,
  runRewriteEval,
  rustParser,
  writeReport,
} from "./rewrite-eval.mjs";
import { createLlamaBackend } from "./rewrite-backend-llama.mjs";

const REAL = join(dirname(fileURLToPath(import.meta.url)), "..");
const pkg = JSON.parse(readFileSync(join(REAL, "package.json"), "utf8"));
const LITE = "qwen3-1.7b-q4km";
const DIRS = ["ja-vi", "vi-ja", "en-vi", "vi-en", "ja-en", "en-ja"];

/** Every script reachable from `name` through `pnpm <script>` calls. */
function reachable(name, seen = new Set()) {
  if (seen.has(name)) return seen;
  seen.add(name);
  const cmd = pkg.scripts[name] ?? "";
  for (const m of cmd.matchAll(/pnpm\s+(?:-C\s+\S+\s+)?([\w:-]+)/g)) {
    if (pkg.scripts[m[1]]) reachable(m[1], seen);
  }
  return seen;
}

describe("pnpm eval wiring", () => {
  it("AC-023-01: has an eval script that test:all never runs", () => {
    expect(pkg.scripts.eval).toBeTruthy();
    const chain = [...reachable("test:all")];
    expect(chain).not.toContain("eval");
    expect(chain).not.toContain("eval:perf");
    for (const s of chain) {
      const cmd = pkg.scripts[s];
      expect(cmd, s).not.toMatch(/--ignored/);
      expect(cmd, s).not.toMatch(/quality_eval/);
    }
    // ... and the cheap check is part of it (AC-023-36).
    expect(chain).toContain("eval:check");
  });
});

describe("pnpm eval:check", () => {
  let root;
  const rewrite = (mutate) => {
    const p = join(root, REPORT);
    const rep = JSON.parse(readFileSync(p, "utf8"));
    mutate(rep);
    writeFileSync(p, JSON.stringify(rep));
  };
  const put = (rel, text) => {
    mkdirSync(dirname(join(root, rel)), { recursive: true });
    writeFileSync(join(root, rel), text);
  };

  beforeEach(() => {
    root = mkdtempSync(join(tmpdir(), "evalcheck-"));
    for (const f of INPUT_FILES) put(f, `content of ${f}`);
    put(CASES, readFileSync(join(REAL, CASES), "utf8"));
    put(REWRITE_RS, "pub const REWRITE_MODELS: &[&str] = &[];");
    put(
      "src-tauri/resources/model-catalog.json",
      JSON.stringify({
        models: [
          {
            id: LITE,
            kind: "translate",
            recommended_for: ["lite"],
            evaluated: true,
            files: [{ path: "model.gguf", sha256: "s1" }],
          },
          {
            id: "qwen3-4b-2507-q4km",
            kind: "translate",
            recommended_for: [],
            evaluated: true,
            files: [{ path: "model.gguf", sha256: "s2" }],
          },
        ],
      }),
    );
    put(
      "tests/eval/thresholds.json",
      JSON.stringify({
        ocr: { vision: { ja: 0.03 } },
        translate: {
          chrf_min: {
            [LITE]: Object.fromEntries(DIRS.map((d) => [d, 35.4])),
            "qwen3-4b-2507-q4km": { "ja-vi": 42.9 },
          },
        },
        perf: { x: 1, [LITE]: { done_p95_ms: 1, rss_peak_mb: 1 } },
      }),
    );
    const inputs = {};
    for (const k of [...INPUT_FILES, THRESHOLDS_KEY]) inputs[k] = hashInput(root, k);
    const row = (over) => ({
      kind: "translate",
      model: LITE,
      set: "flores200",
      dir: "ja-vi",
      status: "PASS",
      value: 40,
      threshold: 35.4,
      n: 100,
      note: "",
      ...over,
    });
    put(
      REPORT,
      JSON.stringify({
        schema: 2,
        sandbox: "macos_seatbelt",
        pass: true,
        partial: false,
        cancelled: false,
        inputs_sha256: inputs,
        models: [{ id: LITE, sha256: "s1" }],
        rows: [
          ...DIRS.map((dir) => row({ dir })),
          row({ kind: "ocr", model: "vision", set: "ocr", dir: "ja", value: 0, n: 5 }),
        ],
      }),
    );
  });
  afterEach(() => rmSync(root, { recursive: true, force: true }));

  it("AC-027-19: schema 2 report must name a valid sandbox; schema 1 only warns", () => {
    // legacy report without the field: still ok, with a warning
    rewrite((r) => {
      delete r.schema;
      delete r.sandbox;
    });
    const legacy = checkReport(root);
    expect(legacy.ok).toBe(true);
    expect((legacy.warnings ?? []).join()).toContain("sandbox");
    rewrite((r) => Object.assign(r, { schema: 2 }));
    expect(checkReport(root).errors.join()).toContain("thiếu trường sandbox");
    rewrite((r) => Object.assign(r, { schema: 2, sandbox: "chroot" }));
    expect(checkReport(root).errors.join()).toContain("sandbox");
    for (const s of SANDBOX_VALUES) {
      rewrite((r) => Object.assign(r, { schema: 2, sandbox: s }));
      expect(checkReport(root)).toEqual({ ok: true, errors: [] });
    }
  });

  it("AC-023-36: passes when the inputs match and every required result passed", () => {
    expect(checkReport(root)).toEqual({ ok: true, errors: [] });
  });

  it("AC-023-36: the committed report matches the repository and runs in under 5 s", () => {
    const t0 = Date.now();
    const r = checkReport(REAL);
    expect(r.errors).toEqual([]);
    expect(Date.now() - t0).toBeLessThan(5000);
  });

  it("AC-023-36: a change of perf thresholds does not invalidate the report", () => {
    const p = join(root, "tests/eval/thresholds.json");
    const t = JSON.parse(readFileSync(p, "utf8"));
    t.perf.x = 2;
    writeFileSync(p, JSON.stringify(t));
    expect(checkReport(root).ok).toBe(true);
  });

  it("AC-023-37: names the changed file and the command to run", () => {
    put("src-tauri/src/translate/prompt.rs", "a new prompt");
    const r = checkReport(root);
    expect(r.ok).toBe(false);
    const msg = r.errors.join("\n");
    expect(msg).toContain("src-tauri/src/translate/prompt.rs");
    expect(msg).toContain("pnpm eval --model qwen3-1.7b-q4km");
    expect(msg).toContain("latest.json");
  });

  it("AC-023-37: a threshold change is detected too", () => {
    const p = join(root, "tests/eval/thresholds.json");
    const t = JSON.parse(readFileSync(p, "utf8"));
    t.translate.chrf_min[LITE]["ja-vi"] = 10;
    writeFileSync(p, JSON.stringify(t));
    expect(checkReport(root).errors.join()).toContain("thresholds.json");
  });

  it("AC-023-38: a result below its threshold fails and is printed", () => {
    rewrite((r) => Object.assign(r.rows[2], { status: "FAIL", value: 30.1, threshold: 47.4 }));
    const r = checkReport(root);
    expect(r.ok).toBe(false);
    expect(r.errors.join("\n")).toMatch(/FAIL qwen3-1\.7b-q4km flores200 en-vi: 30\.1/);
  });

  it("AC-023-38: a missing required result fails (Lite direction, OCR)", () => {
    rewrite((r) => (r.rows = r.rows.filter((x) => x.dir !== "vi-en")));
    expect(checkReport(root).errors.join("\n")).toContain("flores200 vi-en phải PASS");
    rewrite((r) => (r.rows = r.rows.filter((x) => x.kind !== "ocr")));
    expect(checkReport(root).errors.join("\n")).toContain("OCR");
  });

  it("AC-023-38: the 4B model is optional but must pass when present", () => {
    rewrite((r) =>
      r.rows.push({
        kind: "translate",
        model: "qwen3-4b-2507-q4km",
        set: "flores200",
        dir: "ja-vi",
        status: "PASS",
        value: 50,
        threshold: 42.9,
        n: 100,
      }),
    );
    expect(checkReport(root).ok).toBe(true);
    rewrite((r) => (r.rows.at(-1).status = "FAIL"));
    expect(checkReport(root).ok).toBe(false);
  });

  it("AC-023-38: a hand-edited PASS that the numbers contradict is rejected", () => {
    rewrite((r) => Object.assign(r.rows[0], { value: 10 }));
    expect(checkReport(root).errors.join("\n")).toContain("không đạt ngưỡng hiện tại");
    rewrite((r) => Object.assign(r.rows[0], { value: 40, n: 5 }));
    expect(checkReport(root).errors.join("\n")).toContain("5/100");
  });

  it("AC-023-27: the committed Lite results (real M1 run) are at or above the thresholds", () => {
    const rep = JSON.parse(readFileSync(join(REAL, REPORT), "utf8"));
    const th = JSON.parse(readFileSync(join(REAL, "tests/eval/thresholds.json"), "utf8"));
    const rows = rep.rows.filter((r) => r.model === LITE && r.set === "flores200");
    expect(rows.map((r) => r.dir).sort()).toEqual([...DIRS].sort());
    for (const r of rows) expect(r.value).toBeGreaterThanOrEqual(th.translate.chrf_min[LITE][r.dir]);
  });

  it("AC-023-35: a missing report tells how to create it", () => {
    rmSync(join(root, REPORT));
    expect(checkReport(root).errors[0]).toContain("pnpm eval");
  });
});

describe("SPEC-026 catalog gate", () => {
  const six = Object.fromEntries(DIRS.map((d) => [d, 40]));
  const model = (id, extra = {}) => ({ id, kind: "translate", ...extra });
  const full = {
    translate: { chrf_min: { a: six } },
    perf: { a: { done_p95_ms: 1, rss_peak_mb: 1 } },
  };
  const report = { models: [{ id: "a" }] };

  it("AC-026-31: a suggested model needs chrF in 6 directions, perf and a report row", () => {
    const cat = { models: [model("a", { recommended_tiers: ["lite"], evaluated: true })] };
    expect(checkCatalogGate(cat, full, report)).toEqual([]);
    const noChrf = { ...full, translate: { chrf_min: { a: { "ja-vi": 1 } } } };
    expect(checkCatalogGate(cat, noChrf, report).join()).toMatch(/chrf_min/);
    const noPerf = { ...full, perf: { a: { done_p95_ms: 1 } } };
    expect(checkCatalogGate(cat, noPerf, report).join()).toMatch(/rss_peak_mb/);
    expect(checkCatalogGate(cat, full, { models: [] }).join()).toMatch(/latest\.json/);
    // The legacy field counts as a suggestion too.
    const legacy = { models: [model("a", { recommended_for: ["standard"], evaluated: true })] };
    expect(checkCatalogGate(legacy, { translate: {}, perf: {} }, report).length).toBeGreaterThan(0);
  });

  it("AC-026-32: thresholds exist exactly for evaluated models", () => {
    const evaluated = { models: [model("a", { evaluated: true })] };
    expect(checkCatalogGate(evaluated, full, report)).toEqual([]);
    expect(checkCatalogGate(evaluated, { translate: { chrf_min: {} }, perf: {} }, report).join()).toMatch(
      /evaluated: true/,
    );
    const unmeasured = { models: [model("a", { evaluated: false, recommended_tiers: [] })] };
    expect(checkCatalogGate(unmeasured, full, report).join()).toMatch(/chưa đo/);
    expect(checkCatalogGate(unmeasured, { translate: {}, perf: {} }, report)).toEqual([]);
  });

  it("AC-026-31/32: the real catalog and thresholds pass the gate", () => {
    const cat = JSON.parse(readFileSync(join(REAL, "src-tauri/resources/model-catalog.json"), "utf8"));
    const th = JSON.parse(readFileSync(join(REAL, "tests/eval/thresholds.json"), "utf8"));
    const rep = JSON.parse(readFileSync(join(REAL, REPORT), "utf8"));
    expect(checkCatalogGate(cat, th, rep)).toEqual([]);
  });
});

describe("SPEC-045 explain gate", () => {
  const model = (id, extra = {}) => ({ id, kind: "translate", ...extra });
  const ok = { perf: { explain: { a: { load_ms: 1, first_chunk_p95_ms: 1, rss_peak_mb: 1 } } } };
  const report = { models: [{ id: "a" }] };
  const cat = { models: [model("a", { explain_recommended_tiers: ["lite"] }), model("b")] };

  it("AC-045-55: a model suggested to explain needs perf.explain and a report row", () => {
    expect(checkExplainGate(cat, ok, report)).toEqual([]);
    const partial = { perf: { explain: { a: { load_ms: 1, rss_peak_mb: 1 } } } };
    expect(checkExplainGate(cat, partial, report).join()).toMatch(/first_chunk_p95_ms/);
    expect(checkExplainGate(cat, { perf: {} }, report).join()).toMatch(/load_ms/);
    expect(checkExplainGate(cat, ok, { models: [] }).join()).toMatch(/latest\.json/);
    // A model that is not suggested to explain needs nothing.
    expect(checkExplainGate({ models: [model("b")] }, { perf: {} }, { models: [] })).toEqual([]);
  });

  it("AC-045-55: the real catalog, thresholds and report pass the gate", () => {
    const c = JSON.parse(readFileSync(join(REAL, "src-tauri/resources/model-catalog.json"), "utf8"));
    const th = JSON.parse(readFileSync(join(REAL, "tests/eval/thresholds.json"), "utf8"));
    const rep = JSON.parse(readFileSync(join(REAL, REPORT), "utf8"));
    expect(checkExplainGate(c, th, rep)).toEqual([]);
    for (const m of c.models.filter((x) => (x.explain_recommended_tiers ?? []).length > 0)) {
      expect(th.perf.explain[m.id]).toBeTruthy();
    }
  });
});

describe("SPEC-045 eval:perf --explain", () => {
  it("AC-045-56: --explain E --with T runs the explain perf test with both ids", async () => {
    const { plan } = await import("./eval-perf.mjs");
    const single = plan([]);
    expect(single.args).toContain("perf_real");
    expect(single.env).toEqual({});
    const pair = plan(["--explain", "qwen3-1.7b-q4km", "--with", "hy-mt2-1.8b-q4km"]);
    expect(pair.args).toContain("perf_explain");
    expect(pair.env).toEqual({
      FLASHTRANS_PERF_EXPLAIN_ID: "qwen3-1.7b-q4km",
      FLASHTRANS_PERF_MODEL_ID: "hy-mt2-1.8b-q4km",
    });
    expect(() => plan(["--explain", "qwen3-1.7b-q4km"])).toThrow(/--with/);
    expect(pkg.scripts["eval:perf"]).toContain("eval-perf.mjs");
  });
});

describe("SPEC-037 eval:perf --tcache", () => {
  it("NFR-037-03 / NFR-037-09: --tcache runs the translation-memory perf test", async () => {
    const { plan } = await import("./eval-perf.mjs");
    const t = plan(["--tcache"]);
    expect(t.args).toContain("perf_tcache");
    expect(t.args).toContain("--ignored");
    expect(t.env).toEqual({});
    // Through `pnpm eval:perf -- --tcache` the arguments arrive after a `--`.
    expect(plan(["--", "--tcache"]).args).toContain("perf_tcache");
    expect(plan([]).args).not.toContain("perf_tcache");
  });
});

describe("SPEC-041 eval of Gợi ý cách nói", () => {
  const casesText = readFileSync(join(REAL, CASES), "utf8");
  const { cases } = parseCases(casesText);
  const EXPL = {
    vi: "Dạng lịch sự hơn, hợp với ngữ cảnh này.",
    en: "A more polite form that fits this context.",
    ja: "この場面に合う丁寧な言い方です。",
  };
  const REWRITE = {
    casual: "今日の進捗、報告するね。",
    colleague: "今日の進捗を報告します。",
    superior: "本日の進捗をご報告いたします。",
    email: "お疲れ様です。\n本日の進捗をご報告いたします。\nよろしくお願いいたします。",
    chat: "進捗を報告します。",
  };
  const answer = ({ lang, register }, rewrite = REWRITE[register]) =>
    JSON.stringify({
      rewrite,
      explanation: EXPL[lang],
      changes: [{ from: "報告", to: "ご報告", note: EXPL[lang] }],
    });
  const level = { json_valid: 0.95, ja_valid: 0.95, lang_ok: 0.95, forbid_ok: 0.95, register_ok: 0.8 };
  const thresholds = { rewrite: { "fake-model": { vi: level, en: level, ja: level } } };
  const ceilings = { first_chunk_p95_ms: 5000, done_p95_ms: 20000, email_done_p95_ms: 30000 };
  const passRows = () =>
    ["vi", "en", "ja"].flatMap((lang) =>
      REGISTERS.map((register) => ({
        lang,
        register,
        status: "PASS",
        json_valid: 1,
        ja_valid: 1,
        lang_ok: 1,
        forbid_ok: 1,
        register_ok: 1,
        first_chunk_ms_p95: 1200,
        done_ms_p95: 6000,
      })),
    );
  const gateTh = () => ({
    rewrite: { X: { vi: level, en: level, ja: level } },
    perf: { rewrite: { X: ceilings } },
  });
  let root;
  beforeEach(() => {
    root = mkdtempSync(join(tmpdir(), "rewriteeval-"));
    mkdirSync(join(root, "tests/eval/rewrite"), { recursive: true });
    writeFileSync(join(root, CASES), casesText);
    writeFileSync(join(root, "tests/eval/thresholds.json"), JSON.stringify(thresholds));
  });
  afterEach(() => rmSync(root, { recursive: true, force: true }));

  it("AC-041-59: the real cases file is accepted; too few, a missing sentence, a missing field or a repeated id fails", () => {
    expect(checkCases(casesText)).toEqual([]);
    expect(cases.length).toBeGreaterThanOrEqual(30);
    const lines = casesText.trim().split("\n");
    expect(checkCases(lines.slice(0, 29).join("\n")).join()).toMatch(/cần ≥ 30/);
    const without = lines.filter((l) => !l.includes("本日の進捗状況を報告致します。")).join("\n");
    expect(checkCases(without).join()).toMatch(/thiếu câu/);
    for (const field of ["id", "sentence", "forbid"]) {
      const broken = cases.map((c, i) => (i === 3 ? { ...c, [field]: undefined } : c));
      expect(checkCases(broken.map((c) => JSON.stringify(c)).join("\n")).join(), field).toMatch(
        new RegExp(`thiếu ${field}`),
      );
    }
    const dup = cases.map((c, i) => (i === 5 ? { ...c, id: cases[0].id } : c));
    expect(checkCases(dup.map((c) => JSON.stringify(c)).join("\n")).join()).toMatch(/id trùng/);
    const noLang = cases.map((c, i) => (i === 2 ? { ...c, forbid: { vi: [] } } : c));
    expect(checkCases(noLang.map((c) => JSON.stringify(c)).join("\n")).join()).toMatch(/forbid\.en/);
    // The sentence of the report that started this: nouns are not called particles.
    const first = cases.find((c) => c.sentence === "本日の進捗状況を報告致します。");
    expect(first.forbid.vi.join()).toMatch(/particle/);
    expect(first.forbid.vi.join()).toMatch(/ています/);
  });

  it("AC-041-60: a backend that answers well gives PASS for every model x language x context and exit code 0", async () => {
    const lines = [];
    let report;
    const code = await rewriteMain(["--model", "fake-model", "--parser", "js"], {
      root,
      backend: async (q) => answer(q),
      out: (l) => lines.push(l),
      report: (r) => (report = r),
    });
    expect(code).toBe(0);
    expect(report.rows).toHaveLength(3 * 5);
    for (const r of report.rows) {
      expect(r.status).toBe("PASS");
      for (const m of ["json_valid", "ja_valid", "lang_ok", "register_ok", "forbid_ok"]) {
        expect(r[m], `${r.lang} ${r.register} ${m}`).toBe(1);
      }
    }
    expect(lines.every((l) => l.startsWith("PASS rewrite fake-model"))).toBe(true);
  });

  it("AC-041-61: a drop of register_ok for superior under its threshold fails with the details", async () => {
    // ≥ 25 % of the cases fail, so register_ok ends at least 0,05 under the 0,8 threshold.
    const bad = new Set(cases.slice(0, Math.ceil(cases.length * 0.25)).map((c) => c.sentence));
    const lines = [];
    const code = await rewriteMain(["--model", "fake-model", "--parser", "js"], {
      root,
      backend: async (q) =>
        answer(q, q.register === "superior" && bad.has(q.sentence) ? "報告するね" : undefined),
      out: (l) => lines.push(l),
    });
    expect(code).toBe(1);
    const fails = lines.filter((l) => l.startsWith("FAIL"));
    expect(fails.length).toBeGreaterThan(0);
    expect(fails[0]).toMatch(
      /FAIL rewrite fake-model vi superior: register_ok = 0\.(7[0-5]|[0-6]\d)\d* \(ngưỡng 0\.8\)/,
    );
    expect(fails.every((l) => l.includes("superior"))).toBe(true);
  });

  it("AC-041-61: no backend or no model is an error (exit code 2), not a pass", async () => {
    expect(await rewriteMain(["--model", "x"], { root, out: () => {} })).toBe(2);
    expect(await rewriteMain([], { root, backend: async () => "", out: () => {} })).toBe(2);
    // A model without thresholds cannot pass.
    const { rows, pass } = await runRewriteEval({
      cases: cases.slice(0, 2),
      backend: async (q) => answer(q),
      models: ["unknown"],
      thresholds,
    });
    expect(pass).toBe(false);
    expect(rows[0].failures[0].threshold).toBeNull();
  });

  it("AC-041-62: register_ok follows the rule of each context", () => {
    const src = "本日の進捗状況を報告致します。";
    const table = [
      ["casual", "今日の進捗、報告するね。", true],
      ["casual", "報告します。", false],
      ["colleague", "今日の進捗を報告します。", true],
      ["colleague", "今日の進捗、報告するね。", false],
      ["superior", "本日の進捗をご報告いたします。", true],
      ["superior", "報告するね", false],
      ["email", "お疲れ様です。\n本日の進捗を報告します。\nよろしくお願いいたします。", true],
      ["email", "お疲れ様です。\n本日の進捗を報告します。", false],
      ["chat", "進捗を報告します。", true],
      ["chat", "いつもお世話になっております。進捗を報告します。", false],
    ];
    for (const [register, text, want] of table) {
      expect(registerOk(text, register, src), `${register}: ${text}`).toBe(want);
    }
    expect(REGISTERS).toHaveLength(5);
  });

  it("AC-041-22/23: the Node checks agree with langcheck.rs on the same tables", () => {
    const lang = [
      ["Đây là dạng khiêm nhường của する", "vi", true],
      ["This is the humble form", "vi", false],
      ["Day la dang khiem nhuong", "vi", false],
      ["This is the humble form of する", "en", true],
      ["Đây là", "en", false],
      ["「致します」は謙譲語です", "ja", true],
      ["致す is humble", "ja", false],
      ["", "vi", false],
      ["", "en", false],
      ["", "ja", false],
    ];
    for (const [text, l, want] of lang) expect(langOk(text, l), `${text} as ${l}`).toBe(want);
    const ja = [
      ["今日の進捗を報告します。", true],
      ["I will report today's progress.", false],
      ["本日 progress report", false],
      ["報告", false],
    ];
    for (const [text, want] of ja) expect(jaOk(text), text).toBe(want);
  });

  it("AC-041-63: a model in REWRITE_MODELS needs thresholds and a report that passes for the three languages", () => {
    const rows = passRows();
    const report = { rewrite: { X: { rows } } };
    const th = gateTh();
    expect(checkRewriteGate(["X"], th, report).errors).toEqual([]);
    expect(checkRewriteGate(["X"], { rewrite: {} }, report).errors.join()).toMatch(/rewrite\.X\.vi/);
    expect(checkRewriteGate(["X"], th, {}).errors.join()).toMatch(/không có dòng đo/);
    const twoLangs = { rewrite: { X: { rows: rows.filter((r) => r.lang !== "ja") } } };
    expect(checkRewriteGate(["X"], th, twoLangs).errors.join()).toMatch(/ja chat: không có dòng đo/);
    // The numbers are compared with the thresholds: a hand-edited PASS does not help.
    const lowered = {
      rewrite: {
        X: { rows: rows.map((r, i) => (i === 7 ? { ...r, register_ok: 0.5, status: "PASS" } : r)) },
      },
    };
    expect(checkRewriteGate(["X"], th, lowered).errors.join()).toMatch(/register_ok = 0\.5 \(ngưỡng 0\.8\)/);
    // A FAIL written in the file but with numbers above the thresholds is judged by the numbers.
    const marked = { rewrite: { X: { rows: rows.map((r) => ({ ...r, status: "FAIL" })) } } };
    expect(checkRewriteGate(["X"], th, marked).errors).toEqual([]);
    // Times: the ceilings of NFR-041-01, 02 (email has its own) and their presence.
    const slow = {
      rewrite: {
        X: { rows: rows.map((r) => ({ ...r, done_ms_p95: r.register === "email" ? 31000 : 6000 })) },
      },
    };
    expect(checkRewriteGate(["X"], th, slow).errors.join()).toMatch(
      /email: done_ms_p95 = 31000 \(trần 30000\)/,
    );
    const late = { rewrite: { X: { rows: rows.map((r) => ({ ...r, first_chunk_ms_p95: 5001 })) } } };
    expect(checkRewriteGate(["X"], th, late).errors.join()).toMatch(/first_chunk_ms_p95 = 5001/);
    const noPerf = { rewrite: th.rewrite };
    expect(checkRewriteGate(["X"], noPerf, report).errors.join()).toMatch(
      /perf\.rewrite\.X\.first_chunk_p95_ms/,
    );
    // The list is read from the Rust file: empty today, and the check passes.
    expect(readRewriteModels(REAL)).toEqual([]);
    const withTwo = join(root, REWRITE_RS);
    mkdirSync(dirname(withTwo), { recursive: true });
    writeFileSync(withTwo, 'pub const REWRITE_MODELS: &[&str] = &["a", "b-1"];');
    expect(readRewriteModels(root)).toEqual(["a", "b-1"]);
  });

  it("AC-041-64: a model that passed but is not listed is only a warning", () => {
    const g = checkRewriteGate([], gateTh(), { rewrite: { X: { rows: passRows() } } });
    expect(g.errors).toEqual([]);
    expect(g.warnings.join()).toMatch(/X đạt eval rewrite nhưng chưa có trong REWRITE_MODELS/);
  });

  const parity = JSON.parse(readFileSync(join(REAL, "tests/eval/rewrite/parse-parity.json"), "utf8"));

  it("AC-041-60: the Node twin of the parse says what the table says (rewrite_tests.rs checks the Rust side on the same table)", async () => {
    expect(parity.length).toBeGreaterThanOrEqual(12);
    const got = await jsParser(parity);
    parity.forEach((p, i) => {
      for (const k of ["json_valid", "rewrite_ok", "explanation_ok"]) {
        expect(got[i][k], `${p.note}: ${k}`).toBe(p[k]);
      }
    });
  });

  it.skipIf(!process.env.FLASHTRANS_TEST_CARGO)(
    "AC-041-60: the real Rust parser agrees with the table (set FLASHTRANS_TEST_CARGO=1; runs cargo)",
    async () => {
      const got = await rustParser(REAL)(parity);
      parity.forEach((p, i) => {
        for (const k of ["json_valid", "rewrite_ok", "explanation_ok"])
          expect(got[i][k], `${p.note}: ${k}`).toBe(p[k]);
      });
    },
    600_000,
  );

  it("AC-041-63: the report is tied to the files it was measured with", () => {
    const put2 = (rel, text) => {
      mkdirSync(dirname(join(root, rel)), { recursive: true });
      writeFileSync(join(root, rel), text);
    };
    put2("src-tauri/src/dictionary/rewrite.rs", "pub const REWRITE_MODELS: &[&str] = &[];\nfn rules() {}");
    put2("src-tauri/src/dictionary/explain.rs", "fn prompt() {}");
    put2("src-tauri/src/dictionary/langcheck.rs", "fn lang() {}");
    put2("src-tauri/src/dictionary/keigo.tsv", "本日\tformal_word\t今日\tformal word for 今日\n");
    const rows = passRows().map((r) => ({ ...r, model: "X", n: 32 }));
    writeReport(root, { rows });
    const latest = JSON.parse(readFileSync(join(root, "tests/eval/reports/latest.json"), "utf8"));
    expect(Object.keys(latest.rewrite.X.inputs_sha256)).toHaveLength(5);
    const th = gateTh();
    expect(checkRewriteGate(["X"], th, latest, root).errors).toEqual([]);
    // Listing the model in REWRITE_MODELS (after it was measured) does not make the report stale.
    put2("src-tauri/src/dictionary/rewrite.rs", 'pub const REWRITE_MODELS: &[&str] = &["X"];\nfn rules() {}');
    expect(checkRewriteGate(["X"], th, latest, root).errors).toEqual([]);
    // A change of the rules, the table or the cases does.
    for (const [rel, text] of [
      [
        "src-tauri/src/dictionary/rewrite.rs",
        'pub const REWRITE_MODELS: &[&str] = &["X"];\nfn rules() { 1 }',
      ],
      ["src-tauri/src/dictionary/keigo.tsv", "本日\tformal_word\t今日\tchanged\n"],
      [CASES, `${readFileSync(join(root, CASES), "utf8")}\n`],
    ]) {
      const old = readFileSync(join(root, rel), "utf8");
      put2(rel, text);
      expect(checkRewriteGate(["X"], th, latest, root).errors.join(), rel).toMatch(
        new RegExp(`đã đổi từ lần đo.*${rel.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&")}`),
      );
      put2(rel, old);
    }
    // A report without the hashes is stale too.
    const bare = { rewrite: { X: { rows } } };
    expect(checkRewriteGate(["X"], th, bare, root).errors.join()).toMatch(/đã đổi từ lần đo/);
  });

  it("AC-041-60: the prompt of the eval is the one of the app (rewrite_prompt with tokens from the pack)", async () => {
    const pack = process.env.FLASHTRANS_DICT_PACK;
    if (!pack) return; // needs a built pack: dev machine
    const { cargoPayload } = await import("./rewrite-backend-llama.mjs");
    const { payload, max_tokens } = await cargoPayload({
      pack,
      model: "qwen3-4b",
      lang: "vi",
      register: "email",
      sentence: "本日の進捗状況を報告致します。",
    });
    expect(max_tokens).toBe(768);
    expect(payload.messages.map((m) => m.content).join()).toContain("致す: humble");
  }, 600_000);

  it("NFR-041-01: a backend gives the times; the rows carry their p95", async () => {
    const backend = async ({ register }) => ({
      raw: answer({ lang: "vi", register }),
      first_chunk_ms: 1000,
      done_ms: 4000,
    });
    const { rows } = await runRewriteEval({
      cases: cases.slice(0, 5),
      backend,
      models: ["fake-model"],
      thresholds,
      langs: ["vi"],
    });
    for (const r of rows) {
      expect(r.first_chunk_ms_p95).toBe(1000);
      expect(r.done_ms_p95).toBe(4000);
    }
  });

  it("NFR-041-01: the llama backend measures the first text and the end of a streamed answer", async () => {
    const enc = new TextEncoder();
    const sse = (text) =>
      enc.encode(`data: ${JSON.stringify({ choices: [{ delta: { content: text } }] })}\n\n`);
    let t = 0;
    const backend = createLlamaBackend({
      url: "http://127.0.0.1:1",
      now: () => (t += 100),
      payloadFor: async () => ({ payload: { messages: [] }, max_tokens: 512 }),
      fetchImpl: async (url, init) => {
        expect(url).toBe("http://127.0.0.1:1/v1/chat/completions");
        expect(JSON.parse(init.body)).toMatchObject({ max_tokens: 512, stream: true });
        async function* body() {
          yield enc.encode('data: {"choices":[{"delta":{}}]}\n\n');
          yield sse('{"rewrite":');
          yield sse('"今日"}');
          yield enc.encode("data: [DONE]\n\n");
        }
        return { ok: true, body: body() };
      },
    });
    const a = await backend({ model: "m", lang: "vi", register: "chat", sentence: "s" });
    expect(a.raw).toBe('{"rewrite":"今日"}');
    expect(a.first_chunk_ms).toBeGreaterThan(0);
    expect(a.done_ms).toBeGreaterThan(a.first_chunk_ms);
    await expect(
      createLlamaBackend({})({ model: "m", lang: "vi", register: "chat", sentence: "s" }),
    ).rejects.toThrow(/FLASHTRANS_LLAMA_URL/);
  });

  it("AC-041-63: --write-report puts the rows into latest.json, and the gate reads them back", async () => {
    mkdirSync(join(root, "tests/eval/reports"), { recursive: true });
    writeFileSync(join(root, "tests/eval/reports/latest.json"), JSON.stringify({ schema: 1, rows: [] }));
    const code = await rewriteMain(["--model", "fake-model", "--parser", "js", "--write-report"], {
      root,
      backend: async (q) => ({ raw: answer(q), first_chunk_ms: 900, done_ms: 3000 }),
      out: () => {},
    });
    expect(code).toBe(0);
    const latest = JSON.parse(readFileSync(join(root, "tests/eval/reports/latest.json"), "utf8"));
    expect(latest.schema).toBe(1);
    expect(latest.rewrite["fake-model"].rows).toHaveLength(15);
    expect(latest.rewrite["fake-model"].rows[0].failures).toBeUndefined();
    const th = {
      ...thresholds,
      perf: {
        rewrite: { "fake-model": { first_chunk_p95_ms: 5000, done_p95_ms: 20000, email_done_p95_ms: 30000 } },
      },
    };
    expect(checkRewriteGate(["fake-model"], th, latest).errors).toEqual([]);
    // A second model keeps the first one's rows.
    writeReport(root, { rows: [{ model: "other", lang: "vi", register: "chat" }] });
    const again = JSON.parse(readFileSync(join(root, "tests/eval/reports/latest.json"), "utf8"));
    expect(Object.keys(again.rewrite).sort()).toEqual(["fake-model", "other"]);
  });

  it("AC-041-63: the real repository passes the whole check", () => {
    expect(checkReport(REAL)).toMatchObject({ ok: true });
  });
});
