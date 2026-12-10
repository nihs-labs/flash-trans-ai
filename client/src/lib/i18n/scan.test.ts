// Scans for Vietnamese text written straight into code (SPEC-030 AC-030-28 / AC-030-29).
// The UI text lives in `locales/*.json`; code may only hold keys.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { parse } from "svelte/compiler";
import ts from "typescript";
import { describe, expect, it } from "vitest";

const CLIENT = join(__dirname, "..", "..", "..");
const SRC = join(CLIENT, "src");
const RUST = join(CLIENT, "src-tauri", "src");

/** Letters only Vietnamese uses (same set as `VIETNAMESE_ONLY_CHARS` in Rust). */
const VN =
  /[ăâđêôơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹĂÂĐÊÔƠƯẠẢẤẦẨẪẬẮẰẲẴẶẸẺẼẾỀỂỄỆỈỊỌỎỐỒỔỖỘỚỜỞỠỢỤỦỨỪỬỮỰỲỴỶỸ]/;

interface Allow {
  file: string;
  reason: string;
}
const ALLOW: Allow[] = JSON.parse(readFileSync(join(__dirname, "hardcoded-allow.json"), "utf8")).allow;
const allowed = (rel: string) =>
  ALLOW.some((a) => rel === a.file || (a.file.endsWith("/") && rel.startsWith(a.file)));

function walk(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) {
      if (name === "node_modules" || name === "target" || name === "locales") continue;
      walk(p, out);
    } else out.push(p);
  }
  return out;
}

const lineOf = (text: string, index: number) => text.slice(0, index).split("\n").length;

function tsStrings(file: string, text: string): { line: number; text: string }[] {
  const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
  const out: { line: number; text: string }[] = [];
  const visit = (n: ts.Node) => {
    if (
      ts.isStringLiteral(n) ||
      ts.isNoSubstitutionTemplateLiteral(n) ||
      ts.isTemplateHead(n) ||
      ts.isTemplateMiddle(n) ||
      ts.isTemplateTail(n)
    ) {
      out.push({ line: sf.getLineAndCharacterOfPosition(n.getStart(sf)).line + 1, text: n.text });
    }
    ts.forEachChild(n, visit);
  };
  visit(sf);
  return out;
}

function svelteStrings(text: string): { line: number; text: string }[] {
  const out: { line: number; text: string }[] = [];
  const ast = parse(text, { modern: true }) as unknown as Record<string, unknown>;
  const visit = (n: unknown) => {
    if (!n || typeof n !== "object") return;
    if (Array.isArray(n)) return n.forEach(visit);
    const node = n as Record<string, unknown> & { type?: string; start?: number };
    const type = node.type;
    const at = typeof node.start === "number" ? lineOf(text, node.start) : 0;
    if (type === "Text" && typeof node.data === "string") out.push({ line: at, text: node.data });
    else if (type === "Literal" && typeof node.value === "string") out.push({ line: at, text: node.value });
    else if (type === "TemplateElement") {
      const v = node.value as { cooked?: string; raw?: string };
      out.push({ line: at, text: v.cooked ?? v.raw ?? "" });
    }
    for (const [k, v] of Object.entries(node)) {
      if (k === "parent" || k === "loc" || k === "leadingComments" || k === "trailingComments") continue;
      if (v && typeof v === "object") visit(v);
    }
  };
  visit(ast.fragment);
  visit(ast.instance);
  visit(ast.module);
  return out;
}

/** Strings of a Rust file outside comments, `#[cfg(test)]` code and raw/char literals. */
function rustStrings(text: string): { line: number; text: string }[] {
  const cut = text.search(/^\s*#\[cfg\(test\)\]/m);
  const src = cut >= 0 ? text.slice(0, cut) : text;
  const out: { line: number; text: string }[] = [];
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    if (src.startsWith("//", i)) {
      const j = src.indexOf("\n", i);
      i = j < 0 ? src.length : j;
    } else if (src.startsWith("/*", i)) {
      const j = src.indexOf("*/", i + 2);
      i = j < 0 ? src.length : j + 2;
    } else if (c === "r" && /^r#*"/.test(src.slice(i, i + 12)) && !/\w/.test(src[i - 1] ?? " ")) {
      const hashes = /^r(#*)"/.exec(src.slice(i, i + 12))![1];
      const end = `"${hashes}`;
      const start = i + 2 + hashes.length;
      const j = src.indexOf(end, start);
      out.push({ line: lineOf(src, i), text: src.slice(start, j < 0 ? src.length : j) });
      i = j < 0 ? src.length : j + end.length;
    } else if (c === '"') {
      let j = i + 1;
      while (j < src.length && src[j] !== '"') j += src[j] === "\\" ? 2 : 1;
      out.push({ line: lineOf(src, i), text: src.slice(i + 1, j) });
      i = j + 1;
    } else if (c === "'" && (src[i + 2] === "'" || (src[i + 1] === "\\" && src[i + 3] === "'"))) {
      i += src[i + 1] === "\\" ? 4 : 3; // a char literal such as 'ế'
    } else i += 1;
  }
  return out;
}

describe("hard-coded text scan (SPEC-030)", () => {
  it("AC-030-28: no Vietnamese text in TS / Svelte code outside the string sets, tests and the allow-list", () => {
    const bad: string[] = [];
    for (const file of walk(SRC)) {
      const rel = relative(SRC, file).replaceAll("\\", "/");
      if (!/\.(svelte|ts)$/.test(file) || /\.(test|spec)\.ts$/.test(file) || allowed(rel)) continue;
      if (rel.startsWith("lib/i18n/") && rel.endsWith(".json")) continue;
      const text = readFileSync(file, "utf8");
      const found = file.endsWith(".svelte") ? svelteStrings(text) : tsStrings(file, text);
      for (const s of found) if (VN.test(s.text)) bad.push(`${rel}:${s.line}: ${s.text.trim().slice(0, 60)}`);
    }
    expect(bad).toEqual([]);
  }, 20_000);

  it("AC-030-28: every allow-list entry has a reason and points at a file that exists", () => {
    for (const a of ALLOW) {
      expect(a.reason.length, a.file).toBeGreaterThan(10);
      const exists = [SRC, RUST].some((root) => {
        try {
          return statSync(join(root, a.file)) !== undefined;
        } catch {
          return false;
        }
      });
      expect(exists, a.file).toBe(true);
    }
  });

  it("AC-030-34: no 'vi-VN' (or another fixed locale tag) is written in the UI code", () => {
    const bad: string[] = [];
    for (const file of walk(SRC)) {
      const rel = relative(SRC, file).replaceAll("\\", "/");
      if (!/\.(svelte|ts)$/.test(file) || /\.(test|spec)\.ts$/.test(file)) continue;
      const text = readFileSync(file, "utf8");
      const found = file.endsWith(".svelte") ? svelteStrings(text) : tsStrings(file, text);
      for (const s of found)
        if (/^(vi|en|ja)-[A-Z]{2}$/.test(s.text.trim())) bad.push(`${rel}:${s.line}: ${s.text}`);
    }
    expect(bad).toEqual([]);
  });

  it("AC-030-29: no Vietnamese string literal in Rust code outside tests and the allow-list", () => {
    const bad: string[] = [];
    for (const file of walk(RUST)) {
      const rel = relative(RUST, file).replaceAll("\\", "/");
      if (!file.endsWith(".rs") || /(^|\/)tests?\.rs$|_tests\.rs$|(^|\/)tests\//.test(rel) || allowed(rel))
        continue;
      for (const s of rustStrings(readFileSync(file, "utf8"))) {
        if (VN.test(s.text)) bad.push(`${rel}:${s.line}: ${s.text.trim().slice(0, 60)}`);
      }
    }
    expect(bad).toEqual([]);
  }, 20_000);
});
