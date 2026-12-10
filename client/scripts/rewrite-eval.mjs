#!/usr/bin/env node
// Eval of "Gợi ý cách nói" (SPEC-041 §6.5, AC-041-59..62): scores the answers of a model
// to the sentences of tests/eval/rewrite/cases.jsonl with rules only (no LLM judge): JSON
// valid, rewrite is Japanese, explanation in the right language, no forbidden claim, and the
// rewrite fits its context. The answers are judged by `parse_rewrite` of the app (Rust example
// `rewrite_eval parse`), the prompt comes from `rewrite_prompt` (example `rewrite_eval prompt`,
// used by scripts/rewrite-backend-llama.mjs). The model sits behind a backend function, so CI
// runs it with a fake and a dev machine plugs the real one.
//
//   pnpm eval --only rewrite --backend <module.mjs> --model <id>... [--write-report] [--parser js]
//
// The backend module's default export is `async ({ model, lang, register, sentence }) =>
// rawText | { raw, first_chunk_ms, done_ms }`. `--write-report` puts the rows into
// tests/eval/reports/latest.json (`rewrite.<model>.rows`) for `pnpm eval:check`.
// Exit code: 0 all PASS, 1 a metric under its threshold, 2 nothing measured / error.

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const CASES = "tests/eval/rewrite/cases.jsonl";
export const MIN_CASES = 30;
export const REQUIRED_SENTENCE = "本日の進捗状況を報告致します。";
export const LANGS = ["vi", "en", "ja"];
export const REGISTERS = ["casual", "colleague", "superior", "email", "chat"];
export const METRICS = ["json_valid", "ja_valid", "lang_ok", "forbid_ok", "register_ok"];

// ---------------------------------------------------------------- character classes (mirror of langcheck.rs)

const VIETNAMESE_ONLY = "ăâđêôơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ";
const isKana = (c) => /[぀-ゟ゠-ヿㇰ-ㇿｦ-ﾟ]/.test(c);
const isJapanese = (c) => isKana(c) || /[一-鿿㐀-䶿々〆ー]/.test(c);
const isLatin = (c) => /[A-Za-zÀ-ɏḀ-ỿ]/.test(c) && c !== "×" && c !== "÷";
const isVietnameseOnly = (c) => VIETNAMESE_ONLY.includes(c.toLowerCase()) || VIETNAMESE_ONLY.includes(c);

/** J, K, A, V of a text (composed form). */
export function counts(text) {
  const n = { j: 0, k: 0, a: 0, v: 0 };
  for (const c of text.normalize("NFC")) {
    if (isJapanese(c)) {
      n.j += 1;
      if (isKana(c)) n.k += 1;
    } else if (isLatin(c)) n.a += 1;
    if (isVietnameseOnly(c)) n.v += 1;
  }
  return n;
}

const share = (n) => (n.j + n.a > 0 ? n.j / (n.j + n.a) : null);

/** AC-041-22. */
export function langOk(text, lang) {
  const n = counts(text);
  const s = share(n);
  if (s === null && lang !== "vi") return false;
  if (lang === "vi") return n.a >= 1 && n.v >= 1 && n.v / n.a >= 0.08 && s !== null && s <= 0.5;
  if (lang === "en") return n.v === 0 && n.a >= 1 && s !== null && s <= 0.5;
  if (lang === "ja") return n.v === 0 && s !== null && s >= 0.6;
  return false;
}

/** AC-041-23. */
export function jaOk(text) {
  const n = counts(text);
  const s = share(n);
  return n.k >= 1 && n.v === 0 && s !== null && s >= 0.9;
}

// ---------------------------------------------------------------- register_ok (AC-041-62)

const OPENERS = [
  "お疲れ様です",
  "お疲れさまです",
  "いつもお世話になっております",
  "お世話になっております",
  "お世話になります",
  "拝啓",
];
const CLOSERS = ["よろしくお願い", "お願い申し上げます", "お願いいたします", "以上、"];
const PLAIN_END = /(です|ます|でした|ました|ません|ください)$/;
const POLITE_END =
  /(です|ます|でした|ました|ません|でしょう|でしょうか|ですか|ますか|ください|ましょう|ませ|ございます|いたします|ですね|ますね|ですよ|ますよ)$/;
const SUPERIOR_MARKS = [
  /いたし/,
  /申し/,
  /存じ/,
  /おり/,
  /ござい/,
  /いただ/,
  /くださ/,
  /ご[一-鿿]/,
  /お[぀-ゟ一-鿿]+(いただ|くださ|になり|します|いたし|願い)/,
];

/** Sentences of a text, without their closing punctuation. */
export function sentences(text) {
  return text
    .split(/[。！？!?\n]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

const stripEnd = (s) => s.replace(/[よねわ]+$/, "");

/** Does the rewrite fit its context (§6.5)? `source` is the original sentence. */
export function registerOk(text, register, source) {
  const ss = sentences(text);
  if (ss.length === 0) return false;
  const last = ss[ss.length - 1];
  const hasOpener = OPENERS.some((o) => text.includes(o));
  const hasCloser = CLOSERS.some((c) => text.includes(c));
  switch (register) {
    case "casual":
      return !PLAIN_END.test(last) && !PLAIN_END.test(stripEnd(last));
    case "colleague":
      return ss.every((s) => POLITE_END.test(s) || POLITE_END.test(stripEnd(s)));
    case "superior":
      return SUPERIOR_MARKS.some((r) => r.test(text)) && POLITE_END.test(stripEnd(last));
    case "email":
      return hasOpener && hasCloser && text.split("\n").filter((l) => l.trim()).length >= 2;
    case "chat": {
      const n = [...source].length;
      return ss.length <= 2 && [...text].length <= 1.5 * n + 20 && !hasOpener && !hasCloser;
    }
    default:
      return false;
  }
}

// ---------------------------------------------------------------- cases (AC-041-59)

/** @returns {{cases: object[], errors: string[]}} */
export function parseCases(text) {
  const errors = [];
  const cases = [];
  text
    .split("\n")
    .filter((l) => l.trim())
    .forEach((line, i) => {
      try {
        cases.push(JSON.parse(line));
      } catch {
        errors.push(`dòng ${i + 1} không phải JSON`);
      }
    });
  return { cases, errors };
}

/** Errors of a cases file; empty when it is good. */
export function checkCases(text) {
  const { cases, errors } = parseCases(text);
  if (cases.length < MIN_CASES) errors.push(`chỉ có ${cases.length} câu, cần ≥ ${MIN_CASES}`);
  if (!cases.some((c) => c.sentence === REQUIRED_SENTENCE)) errors.push(`thiếu câu 「${REQUIRED_SENTENCE}」`);
  const seen = new Set();
  cases.forEach((c, i) => {
    const where = c.id ?? `#${i + 1}`;
    for (const k of ["id", "sentence", "forbid"]) {
      if (c[k] === undefined || c[k] === null || c[k] === "") errors.push(`${where}: thiếu ${k}`);
    }
    const f = c.forbid;
    if (f !== undefined && f !== null) {
      for (const l of LANGS) {
        if (!Array.isArray(f[l]) || f[l].some((s) => typeof s !== "string"))
          errors.push(`${where}: forbid.${l} phải là mảng chuỗi`);
      }
    }
    if (c.id !== undefined) {
      if (seen.has(c.id)) errors.push(`id trùng: ${c.id}`);
      seen.add(c.id);
    }
  });
  return errors;
}

// ---------------------------------------------------------------- parsing the answers

/**
 * What the checks of the app say about answers: `{ json_valid, rewrite, explanation,
 * rewrite_ok, explanation_ok }` per item `{ raw, source, register, lang }`. The default parser
 * is `parse_rewrite` of the Rust code (example `rewrite_eval`), so the eval judges with the
 * rules the app uses; `jsParser` is the same rules in Node, for tests that must stay fast.
 */
export function rustParser(root) {
  return (items) =>
    new Promise((resolveParse, reject) => {
      const child = spawn(
        "cargo",
        ["run", "-q", "-p", "flashtrans-ai", "--example", "rewrite_eval", "--", "parse"],
        { cwd: root, stdio: ["pipe", "pipe", "inherit"] },
      );
      let stdout = "";
      child.stdout.on("data", (d) => (stdout += d));
      child.on("error", reject);
      child.on("close", (code) => {
        if (code !== 0) return reject(new Error(`rewrite_eval parse thoát với mã ${code}`));
        resolveParse(
          stdout
            .split("\n")
            .filter(Boolean)
            .map((l) => JSON.parse(l)),
        );
      });
      child.stdin.on("error", () => {});
      child.stdin.end(`${items.map((i) => JSON.stringify(i)).join("\n")}\n`);
    });
}

function jsonBody(text) {
  const a = text.indexOf("{");
  const b = text.lastIndexOf("}");
  return a >= 0 && b > a ? text.slice(a, b + 1) : "";
}

function parseJson(raw) {
  try {
    return JSON.parse(jsonBody(String(raw ?? "")));
  } catch {
    return null;
  }
}

/** Node twin of `rewrite_eval parse` (AC-041-22, 23, 27). */
export async function jsParser(items) {
  return items.map(({ raw, source, register, lang }) => {
    const v = parseJson(raw);
    const strings = ["rewrite", "explanation"].every((k) => typeof v?.[k] === "string");
    const changes =
      Array.isArray(v?.changes) &&
      v.changes.every((c) => ["from", "to", "note"].every((k) => typeof c?.[k] === "string"));
    const json_valid = strings && changes;
    const rewrite = typeof v?.rewrite === "string" ? v.rewrite.trim() : "";
    const explanation = typeof v?.explanation === "string" ? v.explanation.trim() : "";
    const limit = register === "email" ? 3 * [...source].length + 200 : 2 * [...source].length + 40;
    const rewrite_ok = jaOk(rewrite) && [...rewrite].length <= limit;
    const explanation_ok = langOk(explanation, lang);
    return {
      json_valid,
      rewrite: rewrite_ok ? rewrite : null,
      explanation: explanation_ok ? explanation : null,
      rewrite_ok,
      explanation_ok,
    };
  });
}

// ---------------------------------------------------------------- scoring

const p95 = (xs) => {
  const s = xs.filter((x) => typeof x === "number").sort((a, b) => a - b);
  return s.length ? s[Math.min(s.length - 1, Math.ceil(0.95 * s.length) - 1)] : null;
};

/**
 * Runs every case for each model x language x context and compares with the thresholds of
 * `thresholds.rewrite.<model>.<lang>` (§4.9). A backend answers with the raw text or
 * `{ raw, first_chunk_ms, done_ms }` (timings feed NFR-041-01, 02).
 * @returns {Promise<{rows: object[], pass: boolean}>}
 */
export async function runRewriteEval({
  cases,
  backend,
  models,
  thresholds,
  parser = jsParser,
  langs = LANGS,
  registers = REGISTERS,
}) {
  const rows = [];
  for (const model of models) {
    for (const lang of langs) {
      const th = thresholds?.rewrite?.[model]?.[lang];
      for (const register of registers) {
        const answers = [];
        for (const c of cases) {
          let a;
          try {
            a = await backend({ model, lang, register, sentence: c.sentence });
          } catch {
            a = "";
          }
          const obj = typeof a === "string" ? { raw: a } : (a ?? { raw: "" });
          answers.push({ ...obj, raw: String(obj.raw ?? "") });
        }
        const parsed = await parser(
          answers.map((a, i) => ({ raw: a.raw, source: cases[i].sentence, register, lang })),
        );
        const tally = Object.fromEntries(METRICS.map((m) => [m, 0]));
        parsed.forEach((p, i) => {
          const explanation = parseJson(answers[i].raw)?.explanation;
          const forbid = cases[i].forbid?.[lang] ?? [];
          const ok = {
            json_valid: p.json_valid,
            ja_valid: p.rewrite_ok,
            lang_ok: p.explanation_ok,
            forbid_ok: p.json_valid && !forbid.some((s) => String(explanation ?? "").includes(s)),
            register_ok: p.rewrite_ok && registerOk(p.rewrite ?? "", register, cases[i].sentence),
          };
          for (const m of METRICS) if (ok[m]) tally[m] += 1;
        });
        const row = { model, lang, register, n: cases.length };
        for (const m of METRICS) row[m] = cases.length ? tally[m] / cases.length : 0;
        const first = p95(answers.map((a) => a.first_chunk_ms));
        const done = p95(answers.map((a) => a.done_ms));
        if (first !== null) row.first_chunk_ms_p95 = first;
        if (done !== null) row.done_ms_p95 = done;
        const failures = [];
        for (const m of METRICS) {
          const want = th?.[m];
          if (typeof want !== "number") failures.push({ metric: m, value: row[m], threshold: null });
          else if (row[m] < want) failures.push({ metric: m, value: row[m], threshold: want });
        }
        row.status = failures.length ? "FAIL" : "PASS";
        row.failures = failures;
        rows.push(row);
      }
    }
  }
  return { rows, pass: rows.length > 0 && rows.every((r) => r.status === "PASS") };
}

/** Files the rewrite results depend on: the rules, the prompt helpers, the honorific table and the cases. */
export const REWRITE_INPUTS = [
  "src-tauri/src/dictionary/rewrite.rs",
  "src-tauri/src/dictionary/explain.rs",
  "src-tauri/src/dictionary/langcheck.rs",
  "src-tauri/src/dictionary/keigo.tsv",
  CASES,
];

/**
 * sha256 of each input. The `REWRITE_MODELS` list is cut out of `rewrite.rs` first: a model is
 * added to it *after* it was measured, which must not make its own report out of date.
 */
export function rewriteInputs(root) {
  const out = {};
  for (const rel of REWRITE_INPUTS) {
    let text;
    try {
      text = readFileSync(join(root, rel), "utf8");
    } catch {
      out[rel] = "(thiếu)";
      continue;
    }
    if (rel.endsWith("rewrite.rs"))
      text = text.replace(/pub const REWRITE_MODELS: &\[&str\] = &\[[^\]]*\];/, "");
    out[rel] = createHash("sha256").update(text).digest("hex");
  }
  return out;
}

/** Puts the rows of `models` into `reports/latest.json` under `rewrite` (SPEC-041 §6.5). */
export function writeReport(root, report, now = new Date()) {
  const path = join(root, "tests/eval/reports/latest.json");
  const latest = existsSync(path) ? JSON.parse(readFileSync(path, "utf8")) : {};
  latest.rewrite ??= {};
  for (const model of new Set(report.rows.map((r) => r.model))) {
    latest.rewrite[model] = {
      generated_at: now.toISOString(),
      inputs_sha256: rewriteInputs(root),
      rows: report.rows
        .filter((r) => r.model === model)
        .map((r) => Object.fromEntries(Object.entries(r).filter(([k]) => k !== "failures"))),
    };
  }
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `${JSON.stringify(latest, null, 2)}\n`);
}

/** The lines printed for a report (one per row; FAIL lines name the metric, value and threshold). */
export function formatReport(report) {
  const lines = [];
  for (const r of report.rows) {
    const head = `${r.status} rewrite ${r.model} ${r.lang} ${r.register}`;
    if (r.status === "PASS") {
      lines.push(`${head}: ${METRICS.map((m) => `${m} ${r[m].toFixed(2)}`).join(", ")}`);
    } else {
      for (const f of r.failures) {
        lines.push(`${head}: ${f.metric} = ${f.value.toFixed(2)} (ngưỡng ${f.threshold ?? "chưa có"})`);
      }
    }
  }
  return lines;
}

// ---------------------------------------------------------------- command line

/**
 * `main(argv, { root, backend, out })` → exit code. `backend` overrides `--backend` (tests).
 */
export async function main(argv, opts = {}) {
  const here = dirname(fileURLToPath(import.meta.url));
  const out = opts.out ?? ((l) => console.log(l));
  const arg = (name) => {
    const i = argv.indexOf(name);
    return i >= 0 ? argv[i + 1] : undefined;
  };
  const root = opts.root ?? (arg("--root") ? resolve(arg("--root")) : join(here, ".."));
  const models = argv.flatMap((a, i) => (a === "--model" ? [argv[i + 1]] : []));
  let backend = opts.backend;
  if (!backend && arg("--backend")) {
    backend = (await import(pathToFileURL(resolve(arg("--backend"))).href)).default;
  }
  if (!backend) {
    out(
      "rewrite: chưa có backend model. Dùng --backend <module.mjs> (xuất hàm mặc định trả chữ thô của model).",
    );
    return 2;
  }
  if (models.length === 0) {
    out("rewrite: cần ít nhất một --model <id>");
    return 2;
  }
  const casesPath = join(root, CASES);
  if (!existsSync(casesPath)) {
    out(`rewrite: thiếu ${CASES}`);
    return 2;
  }
  const bad = checkCases(readFileSync(casesPath, "utf8"));
  if (bad.length) {
    for (const e of bad) out(`rewrite: ${e}`);
    return 2;
  }
  const thresholds = JSON.parse(readFileSync(join(root, "tests/eval/thresholds.json"), "utf8"));
  const { cases } = parseCases(readFileSync(casesPath, "utf8"));
  const parser = opts.parser ?? (arg("--parser") === "js" ? jsParser : rustParser(join(here, "..")));
  let report;
  try {
    report = await runRewriteEval({ cases, backend, models, thresholds, parser });
  } catch (e) {
    out(`rewrite: ${e.message}`);
    return 2;
  }
  for (const l of formatReport(report)) out(l);
  opts.report?.(report);
  if (argv.includes("--write-report")) writeReport(root, report);
  return report.pass ? 0 : 1;
}

const isMain = process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) process.exit(await main(process.argv.slice(2)));
