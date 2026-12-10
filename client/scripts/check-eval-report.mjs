#!/usr/bin/env node
// `pnpm eval:check` (SPEC-023 AC-023-35..38): checks that the committed eval report
// `tests/eval/reports/latest.json` still matches the code and data it was
// measured with, and that every required result passed. No model needed (< 1 s).
//
// Usage: node scripts/check-eval-report.mjs [--root <dir>]

import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CASES, checkCases, rewriteInputs } from "./rewrite-eval.mjs";

export const REPORT = "tests/eval/reports/latest.json";
export const THRESHOLDS_KEY = "tests/eval/thresholds.json#ocr+translate";
/** Mirrors `INPUT_FILES` in src-tauri/tests/eval_support/report.rs. */
export const INPUT_FILES = [
  "src-tauri/src/translate/prompt.rs",
  "src-tauri/src/translate/postprocess.rs",
  "src-tauri/resources/model-catalog.json",
  "scripts/fetch-llama.sh",
  "tests/eval/translate/flores200/MANIFEST.json",
  "tests/eval/translate/flores200/vie_Latn.devtest.100.txt",
  "tests/eval/translate/flores200/eng_Latn.devtest.100.txt",
  "tests/eval/translate/flores200/jpn_Jpan.devtest.100.txt",
  "tests/eval/translate/short/short.jsonl",
  "tests/eval/translate/fixtures/chrf-sacrebleu.json",
];
/** Same names as `SandboxStatus::mechanism` (src-tauri/src/sandbox), or `off`. */
export const SANDBOX_VALUES = [
  "macos_seatbelt",
  "windows_appcontainer",
  "linux_seccomp_landlock",
  "linux_seccomp",
  "off",
];
const DIRS = ["ja-vi", "vi-ja", "en-vi", "vi-en", "ja-en", "en-ja"];
const RERUN = "pnpm eval --model qwen3-1.7b-q4km   (rồi commit tests/eval/reports/latest.json)";

const sha = (buf) => createHash("sha256").update(buf).digest("hex");

/** Compact JSON with sorted keys; same as `canonical()` in report.rs. */
export const canonical = (v) =>
  v === null || typeof v !== "object"
    ? JSON.stringify(v)
    : Array.isArray(v)
      ? `[${v.map(canonical).join(",")}]`
      : `{${Object.keys(v)
          .sort()
          .map((k) => `${JSON.stringify(k)}:${canonical(v[k])}`)
          .join(",")}}`;

export function hashInput(root, key) {
  if (key === THRESHOLDS_KEY) {
    const t = JSON.parse(readFileSync(join(root, "tests/eval/thresholds.json"), "utf8"));
    return sha(canonical({ ocr: t.ocr, translate: t.translate }));
  }
  return sha(readFileSync(join(root, key)));
}

/** The "Lite" model of the catalog (ADR-002): its 6 directions are mandatory. */
function liteModel(root) {
  const cat = JSON.parse(readFileSync(join(root, "src-tauri/resources/model-catalog.json"), "utf8"));
  return cat.models.find((m) => m.kind === "translate" && (m.recommended_for ?? []).includes("lite"))?.id;
}

/** Tiers a model is suggested for: `recommended_tiers`, else the legacy `recommended_for`. */
export function recommendedTiers(m) {
  if (Array.isArray(m.recommended_tiers)) return m.recommended_tiers;
  return (m.recommended_for ?? []).flatMap((t) =>
    t === "lite" ? ["tiny", "lite"] : t === "standard" ? ["standard", "plus", "max"] : [t],
  );
}

/**
 * SPEC-026 AC-026-31 / 32: a translate model may be suggested only when it has
 * a quality floor in all 6 directions, perf ceilings and a row in the report;
 * a model without measurements must not carry thresholds.
 * @returns {string[]} errors
 */
export function checkCatalogGate(catalog, thresholds, report) {
  const errors = [];
  const chrf = thresholds.translate?.chrf_min ?? {};
  const perf = thresholds.perf ?? {};
  const measured = new Set((report?.models ?? []).map((m) => m.id));
  for (const m of catalog.models.filter((x) => x.kind === "translate")) {
    if (recommendedTiers(m).length > 0) {
      const missing = DIRS.filter((d) => typeof chrf[m.id]?.[d] !== "number");
      if (missing.length)
        errors.push(`${m.id} được đề xuất nhưng thiếu translate.chrf_min (${missing.join(", ")})`);
      for (const k of ["done_p95_ms", "rss_peak_mb"]) {
        if (typeof perf[m.id]?.[k] !== "number")
          errors.push(`${m.id} được đề xuất nhưng thiếu perf.${k} trong thresholds.json`);
      }
      if (!measured.has(m.id))
        errors.push(`${m.id} được đề xuất nhưng không có trong tests/eval/reports/latest.json`);
    }
    if (m.evaluated === true && !chrf[m.id])
      errors.push(`${m.id} có evaluated: true nhưng thiếu translate.chrf_min.${m.id}`);
    if (m.evaluated !== true && (chrf[m.id] || perf[m.id]))
      errors.push(`${m.id} chưa đo (evaluated ≠ true) nhưng đã có ngưỡng trong thresholds.json`);
  }
  return errors;
}

/**
 * SPEC-045 AC-045-55: a model suggested to explain in the Dictionary
 * (`explain_recommended_tiers` not empty) needs the load / first-chunk / RSS
 * ceilings of `perf.explain.<id>` and a row in the report.
 * @returns {string[]} errors
 */
export function checkExplainGate(catalog, thresholds, report) {
  const errors = [];
  const perf = thresholds.perf?.explain ?? {};
  const measured = new Set((report?.models ?? []).map((m) => m.id));
  for (const m of catalog.models.filter((x) => x.kind === "translate")) {
    if (!Array.isArray(m.explain_recommended_tiers) || m.explain_recommended_tiers.length === 0) continue;
    for (const k of ["load_ms", "first_chunk_p95_ms", "rss_peak_mb"]) {
      if (typeof perf[m.id]?.[k] !== "number")
        errors.push(
          `${m.id} được đề xuất để giải thích nhưng thiếu perf.explain.${m.id}.${k} trong thresholds.json`,
        );
    }
    if (!measured.has(m.id))
      errors.push(`${m.id} được đề xuất để giải thích nhưng không có trong tests/eval/reports/latest.json`);
  }
  return errors;
}

export const REWRITE_RS = "src-tauri/src/dictionary/rewrite.rs";

/** Ids in `REWRITE_MODELS` of rewrite.rs (SPEC-041 §6.4: read by regex, one list for Rust and `eval:check`). */
export function readRewriteModels(root) {
  const src = readFileSync(join(root, REWRITE_RS), "utf8");
  const m = /pub const REWRITE_MODELS: &\[&str\] = &\[([^\]]*)\];/.exec(src);
  if (!m) throw new Error(`không thấy REWRITE_MODELS trong ${REWRITE_RS}`);
  return [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
}

const REWRITE_LANGS = ["vi", "en", "ja"];
const REWRITE_METRICS = ["json_valid", "ja_valid", "lang_ok", "forbid_ok", "register_ok"];
const REWRITE_REGISTERS = ["casual", "colleague", "superior", "email", "chat"];

const REWRITE_PERF = ["first_chunk_p95_ms", "done_p95_ms", "email_done_p95_ms"];

/**
 * What is wrong with the measured rows of `id` (empty = good). The numbers are compared with
 * the current thresholds, the `status` written in the file is not trusted (as AC-023-38), and
 * the times of the first text / the end with the ceilings of `perf.rewrite.<id>` (NFR-041-01, 02).
 */
function rewriteRowProblems(report, thresholds, id) {
  const rows = report?.rewrite?.[id]?.rows ?? [];
  const th = thresholds.rewrite?.[id] ?? {};
  const ceil = thresholds.perf?.rewrite?.[id] ?? {};
  const problems = [];
  for (const lang of REWRITE_LANGS) {
    for (const register of REWRITE_REGISTERS) {
      const where = `${id} ${lang} ${register}`;
      const row = rows.find((x) => x.lang === lang && x.register === register);
      if (!row) {
        problems.push(`${where}: không có dòng đo`);
        continue;
      }
      for (const m of REWRITE_METRICS) {
        const want = th[lang]?.[m];
        if (typeof row[m] !== "number" || typeof want !== "number" || row[m] < want)
          problems.push(`${where}: ${m} = ${row[m] ?? "—"} (ngưỡng ${want ?? "—"})`);
      }
      const limit = register === "email" ? ceil.email_done_p95_ms : ceil.done_p95_ms;
      if (typeof ceil.first_chunk_p95_ms === "number" && !(row.first_chunk_ms_p95 <= ceil.first_chunk_p95_ms))
        problems.push(
          `${where}: first_chunk_ms_p95 = ${row.first_chunk_ms_p95 ?? "—"} (trần ${ceil.first_chunk_p95_ms})`,
        );
      if (typeof limit === "number" && !(row.done_ms_p95 <= limit))
        problems.push(`${where}: done_ms_p95 = ${row.done_ms_p95 ?? "—"} (trần ${limit})`);
    }
  }
  return problems;
}

/**
 * SPEC-041 AC-041-63, 64: a model in `REWRITE_MODELS` needs thresholds for the three languages and
 * a report with every row PASS. A model that passed but is not listed only gets a warning.
 * @returns {{errors: string[], warnings: string[]}}
 */
export function checkRewriteGate(models, thresholds, report, root) {
  const errors = [];
  const warnings = [];
  const th = thresholds.rewrite ?? {};
  for (const id of models) {
    for (const l of REWRITE_LANGS) {
      const missing = REWRITE_METRICS.filter((k) => typeof th[id]?.[l]?.[k] !== "number");
      if (missing.length)
        errors.push(
          `${id} có trong REWRITE_MODELS nhưng thiếu rewrite.${id}.${l} (${missing.join(", ")}) trong thresholds.json`,
        );
    }
    for (const k of REWRITE_PERF) {
      if (typeof thresholds.perf?.rewrite?.[id]?.[k] !== "number")
        errors.push(
          `${id} có trong REWRITE_MODELS nhưng thiếu perf.rewrite.${id}.${k} trong thresholds.json`,
        );
    }
    if (root) {
      // The numbers were measured with these files: a change of the rules, the prompt, the
      // table or the cases makes them out of date (as the inputs of the translation report).
      const now = rewriteInputs(root);
      const was = report?.rewrite?.[id]?.inputs_sha256 ?? {};
      const changed = Object.keys(now).filter((k) => was[k] !== now[k]);
      if (changed.length)
        errors.push(
          `${id}: đầu vào của eval rewrite đã đổi từ lần đo (${changed.join(", ")}). Chạy lại pnpm eval --only rewrite --write-report`,
        );
    }
    const problems = rewriteRowProblems(report, thresholds, id);
    if (problems.length)
      errors.push(
        `${id} có trong REWRITE_MODELS nhưng latest.json không đạt rewrite cho cả 3 ngôn ngữ × 5 ngữ cảnh: ${problems.join("; ")}`,
      );
  }
  for (const id of Object.keys(th)) {
    if (!models.includes(id) && rewriteRowProblems(report, thresholds, id).length === 0)
      warnings.push(`${id} đạt eval rewrite nhưng chưa có trong REWRITE_MODELS (chủ động chưa bật?)`);
  }
  return { errors, warnings };
}

/** @returns {{ok: boolean, errors: string[], warnings?: string[]}} */
export function checkReport(root) {
  const errors = [];
  const warnings = [];
  const path = join(root, REPORT);
  if (!existsSync(path)) {
    return { ok: false, errors: [`thiếu ${REPORT}. Chạy: ${RERUN}`] };
  }
  let rep;
  try {
    rep = JSON.parse(readFileSync(path, "utf8"));
  } catch (e) {
    return { ok: false, errors: [`${REPORT} không phải JSON hợp lệ: ${e.message}`] };
  }

  const inputs = rep.inputs_sha256 ?? {};
  for (const key of [...INPUT_FILES, THRESHOLDS_KEY]) {
    if (!(key in inputs)) errors.push(`báo cáo không ghi sha256 của ${key}`);
  }
  const changed = [];
  for (const [key, want] of Object.entries(inputs)) {
    let got;
    try {
      got = hashInput(root, key);
    } catch {
      got = "(không đọc được)";
    }
    if (got !== want) changed.push(key);
  }
  if (changed.length) {
    errors.push(`đầu vào của eval đã đổi từ lần đo gần nhất: ${changed.join(", ")}. Chạy: ${RERUN}`);
  }

  // SPEC-027 AC-027-19: the sandbox llama-server ran in. Reports of schema 1 (measured before
  // the field existed) cannot be given it truthfully, so they only get a warning.
  if (rep.sandbox === undefined) {
    if ((rep.schema ?? 1) >= 2) errors.push("báo cáo (schema 2) thiếu trường sandbox (AC-027-19)");
    else warnings.push("báo cáo cũ chưa ghi sandbox (AC-027-19); lần chạy eval tới sẽ ghi");
  } else if (!SANDBOX_VALUES.includes(rep.sandbox)) {
    errors.push(
      `sandbox = ${JSON.stringify(rep.sandbox)} không hợp lệ (cho phép: ${SANDBOX_VALUES.join(", ")})`,
    );
  }

  const rows = rep.rows ?? [];
  for (const r of rows) {
    if (r.status === "FAIL" || r.status === "ERROR") {
      errors.push(
        `${r.status} ${r.model} ${r.set} ${r.dir}: ${r.value ?? "—"} (ngưỡng ${r.threshold ?? "—"}) ${r.note ?? ""}`.trim(),
      );
    }
  }
  // A PASS row must be backed by its numbers and by the *current* thresholds.
  const th = JSON.parse(readFileSync(join(root, "tests/eval/thresholds.json"), "utf8"));
  const cat = JSON.parse(readFileSync(join(root, "src-tauri/resources/model-catalog.json"), "utf8"));
  for (const r of rows.filter((x) => x.status === "PASS")) {
    const id = `${r.model} ${r.set} ${r.dir}`;
    const want =
      r.kind === "ocr"
        ? (th.ocr?.[r.model]?.[r.dir] ?? NaN) * 100
        : th.translate?.chrf_min?.[r.model]?.[r.dir];
    if (typeof r.value !== "number" || typeof want !== "number" || Number.isNaN(want)) {
      errors.push(`dòng PASS ${id} thiếu số đo hoặc ngưỡng trong thresholds.json`);
    } else if (r.kind === "ocr" ? r.value > want + 1e-9 : r.value < want) {
      errors.push(`dòng PASS ${id} không đạt ngưỡng hiện tại: ${r.value} (ngưỡng ${want})`);
    }
    if (r.set === "flores200" && r.n !== 100) errors.push(`dòng ${id} chỉ đo ${r.n}/100 câu`);
  }
  for (const m of rep.models ?? []) {
    const c = cat.models.find((x) => x.id === m.id)?.files?.find((f) => f.path.endsWith(".gguf"));
    if (!c || c.sha256 !== m.sha256)
      errors.push(`sha256 của model ${m.id} trong báo cáo không khớp model-catalog.json`);
  }
  const ver = /^VERSION="([^"]+)"/m.exec(readFileSync(join(root, "scripts/fetch-llama.sh"), "utf8"))?.[1];
  if (rep.llama_server !== ver)
    errors.push(`llama-server trong báo cáo (${rep.llama_server}) khác fetch-llama.sh (${ver})`);

  errors.push(...checkCatalogGate(cat, th, rep));
  errors.push(...checkExplainGate(cat, th, rep));
  // SPEC-041: the rewrite sentences and the list of models allowed to use it.
  const casesPath = join(root, CASES);
  if (!existsSync(casesPath)) errors.push(`thiếu ${CASES}`);
  else errors.push(...checkCases(readFileSync(casesPath, "utf8")).map((e) => `${CASES}: ${e}`));
  try {
    const gate = checkRewriteGate(readRewriteModels(root), th, rep, root);
    errors.push(...gate.errors);
    warnings.push(...gate.warnings);
  } catch (e) {
    errors.push(e.message);
  }
  const lite = liteModel(root);
  if (!lite) errors.push("danh mục không có model Lite (recommended_for: lite)");
  for (const d of DIRS) {
    const r = rows.find(
      (x) => x.kind === "translate" && x.model === lite && x.set === "flores200" && x.dir === d,
    );
    if (r?.status !== "PASS") {
      errors.push(
        `thiếu kết quả bắt buộc: ${lite} flores200 ${d} phải PASS (hiện: ${r?.status ?? "không có"}). Chạy: ${RERUN}`,
      );
    }
  }
  const ocrOk = rows.some((r) => r.kind === "ocr" && r.status === "PASS");
  if (!ocrOk)
    errors.push("thiếu kết quả bắt buộc: OCR của ít nhất một engine chạy được trên máy đo phải PASS");
  if (rep.pass !== true) errors.push('báo cáo có "pass": false');
  if (rep.partial || rep.cancelled) errors.push("báo cáo là bản chạy thử / bị huỷ, không dùng được");
  return { ok: errors.length === 0, errors, ...(warnings.length ? { warnings } : {}) };
}

const isMain = process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const i = process.argv.indexOf("--root");
  const root = i >= 0 ? resolve(process.argv[i + 1]) : join(dirname(fileURLToPath(import.meta.url)), "..");
  const { ok, errors, warnings = [] } = checkReport(root);
  for (const w of warnings) console.warn(`eval:check cảnh báo: ${w}`);
  if (ok) {
    console.log("eval:check OK — báo cáo eval khớp với code và dữ liệu hiện tại");
  } else {
    console.error("eval:check THẤT BẠI:");
    for (const e of errors) console.error(`  - ${e}`);
    process.exit(1);
  }
}
