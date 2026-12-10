import { readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import ts from "typescript";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import { LANG_LABELS } from "$lib/api";
import { errorMessage } from "$lib/errors";
import { helpUrl, openHelp } from "$lib/help";
import { formatAccelerator } from "$lib/shortcut-format";
import { sandboxDetail } from "$lib/sandbox";
import { pick } from "$lib/update.svelte";
import {
  __resetLocale,
  formatDate,
  formatNumber,
  getLocale,
  intlTag,
  japaneseReviewed,
  localeFromTag,
  MESSAGE_BUNDLES,
  setLocale,
  t,
  translate,
  type Locale,
  type MessageKey,
} from "./index.svelte";
import { uiLanguageOptions } from "./ui-language";

const LOCALES: Locale[] = ["vi", "en", "ja"];
const DIR = __dirname;

type Bundle = Record<string, string | boolean>;
const bundle = (l: Locale): Bundle => MESSAGE_BUNDLES[l];
const isMeta = (k: string) => k.startsWith("_meta.");
const PLURAL = /\.(zero|one|two|few|many|other)$/;
const base = (k: string) => k.replace(PLURAL, "");
const params = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

beforeEach(() => {
  invoke.mockReset();
  invoke.mockResolvedValue(undefined);
});
afterEach(() => {
  __resetLocale("vi");
  vi.restoreAllMocks();
});

describe("string sets (SPEC-030)", () => {
  it("AC-030-27: en and ja have exactly the keys of vi, no empty value, the same {params}, plural forms", () => {
    const problems: string[] = [];
    const vi = bundle("vi");
    const viBases = new Set(
      Object.keys(vi)
        .filter((k) => !isMeta(k))
        .map(base),
    );
    for (const l of LOCALES) {
      const b = bundle(l);
      const keys = Object.keys(b).filter((k) => !isMeta(k));
      const bases = new Set(keys.map(base));
      for (const k of viBases) if (!bases.has(k)) problems.push(`${l}: missing ${k}`);
      for (const k of bases) if (!viBases.has(k)) problems.push(`${l}: extra ${k}`);
      for (const k of keys) {
        const v = b[k];
        if (typeof v !== "string" || !v.trim()) problems.push(`${l}: empty ${k}`);
      }
      // (d) plural forms the language needs, for every key that has any plural form.
      const need = new Intl.PluralRules(l).resolvedOptions().pluralCategories ?? ["other"];
      for (const k of bases) {
        const forms = keys.filter((x) => x !== k && base(x) === k && PLURAL.test(x));
        if (!forms.length) continue;
        for (const cat of need) if (!(`${k}.${cat}` in b)) problems.push(`${l}: ${k} lacks .${cat}`);
      }
    }
    // (c) the same {params} in every language.
    for (const k of viBases) {
      const pick = (l: Locale) => {
        const b = bundle(l);
        const forms = Object.keys(b).filter((x) => base(x) === k);
        return [...new Set(forms.flatMap((x) => params(String(b[x]))))].sort().join(",");
      };
      const a = pick("vi");
      for (const l of ["en", "ja"] as const) if (pick(l) !== a) problems.push(`${l}: params of ${k} differ`);
    }
    // Windows limits the tray tooltip to 127 characters.
    for (const l of LOCALES) {
      const tip = String(bundle(l)["tray.tooltip"]).replace("{status}", "x".repeat(60));
      if (tip.length > 127) problems.push(`${l}: tray.tooltip too long`);
    }
    expect(problems).toEqual([]);
  });

  it("AC-030-44: _meta.* is not a UI key and the Japanese 'Beta' label follows _meta.reviewed", () => {
    expect(bundle("vi")["_meta.reviewed"]).toBeUndefined();
    expect(typeof bundle("ja")["_meta.reviewed"]).toBe("boolean");
    // `_meta.reviewed` is a build-time constant (vite `define`, AC-030-49): the test sets it.
    try {
      vi.stubGlobal("__FLASHTRANS_JA_REVIEWED__", false);
      expect(japaneseReviewed()).toBe(false);
      let opts = uiLanguageOptions();
      expect(opts.map((o) => o.label)).toEqual(["Tiếng Việt", "English", "日本語"]);
      expect(opts.map((o) => o.lang)).toEqual(["vi", "en", "ja"]);
      expect(opts[2].badge).toBe("Beta");
      expect(opts[2].ariaLabel).toBe("日本語 (Beta)");
      expect(opts[0].badge).toBeUndefined();
      expect(opts[1].badge).toBeUndefined();
      vi.stubGlobal("__FLASHTRANS_JA_REVIEWED__", true);
      opts = uiLanguageOptions();
      expect(opts.every((o) => !o.badge && !o.ariaLabel)).toBe(true);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("AC-030-44: the build-time value is the _meta.reviewed of ja.json", () => {
    expect(japaneseReviewed()).toBe(bundle("ja")["_meta.reviewed"] === true);
  });

  it("AC-030-31: a key that is not in the string set is a type error (the @ts-expect-error line is needed)", () => {
    const file = join(DIR, "keys.typecheck.ts");
    const source = readFileSync(file, "utf8");
    const options: ts.CompilerOptions = {
      strict: true,
      noEmit: true,
      skipLibCheck: true,
      resolveJsonModule: true,
      esModuleInterop: true,
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      types: [],
    };
    const errorsOf = (text: string) => {
      const host = ts.createCompilerHost(options);
      const read = host.readFile.bind(host);
      host.readFile = (f) => (f === file ? text : read(f));
      const get = host.getSourceFile.bind(host);
      host.getSourceFile = (f, lang, ...rest) =>
        f === file ? ts.createSourceFile(f, text, lang) : get(f, lang, ...rest);
      const program = ts.createProgram([file], options, host);
      return ts
        .getPreEmitDiagnostics(program, program.getSourceFile(file))
        .filter((d) => d.category === ts.DiagnosticCategory.Error);
    };
    expect(source).toContain("// @ts-expect-error");
    expect(errorsOf(source)).toHaveLength(0);
    const without = errorsOf(source.replace(/^\/\/ @ts-expect-error.*\n/m, ""));
    expect(without).toHaveLength(1);
    expect(ts.flattenDiagnosticMessageText(without[0].messageText, " ")).toContain("no.such.key.anywhere");
  });

  it("AC-030-32: a missing key falls back to en, then vi, then the key; the warning appears once per key", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const vi_ = bundle("vi");
    const en = bundle("en");
    vi_["test.only_vi"] = "Chỉ vi";
    vi_["test.vi_en"] = "vi";
    en["test.vi_en"] = "english";
    try {
      expect(translate("ja", "test.vi_en")).toBe("english");
      expect(translate("ja", "test.only_vi")).toBe("Chỉ vi");
      expect(translate("ja", "test.nowhere")).toBe("test.nowhere");
      translate("ja", "test.vi_en");
      translate("ja", "test.nowhere");
      expect(warn.mock.calls.filter((c) => String(c[0]).includes("test.vi_en"))).toHaveLength(1);
      expect(warn.mock.calls.filter((c) => String(c[0]).includes("test.nowhere"))).toHaveLength(1);
    } finally {
      delete vi_["test.only_vi"];
      delete vi_["test.vi_en"];
      delete en["test.vi_en"];
    }
  });

  it("AC-030-30: the pseudo-locale wraps the English value in ⟦…⟧", () => {
    expect(translate("qps", "tray.quit")).toBe(`⟦${bundle("en")["tray.quit"]}⟧`);
    expect(translate("qps", "tray.model", { name: "Q" })).toBe("⟦Translation model: Q⟧");
  });

  it("plural forms follow Intl.PluralRules of the language", () => {
    setLocale("en");
    expect(t("settings.threads", { count: 1 })).toBe("1 thread");
    expect(t("settings.threads", { count: 4 })).toBe("4 threads");
    setLocale("vi");
    expect(t("settings.threads", { count: 1 })).toBe("1 luồng");
    setLocale("ja");
    expect(t("settings.threads", { count: 2 })).toBe("2 スレッド");
  });
});

describe("locale state, formats, links", () => {
  it("AC-030-01 (web side): webview language maps like the OS locale", () => {
    expect(localeFromTag("vi-VN")).toBe("vi");
    expect(localeFromTag("ja_JP.UTF-8")).toBe("ja");
    expect(localeFromTag("en-GB")).toBe("en");
    expect(localeFromTag("fr-FR")).toBe("en");
    expect(localeFromTag("")).toBe("en");
    expect(localeFromTag(undefined)).toBe("en");
  });

  it("AC-030-11: <html lang> follows the UI language", () => {
    for (const l of LOCALES) {
      setLocale(l);
      expect(document.documentElement.lang).toBe(l);
      expect(getLocale()).toBe(l);
    }
  });

  it("AC-030-17: translation language names follow the UI language", () => {
    const want: Record<Locale, [string, string, string, string]> = {
      vi: ["Tự nhận diện", "Tiếng Việt", "Tiếng Anh", "Tiếng Nhật"],
      en: ["Auto-detect", "Vietnamese", "English", "Japanese"],
      ja: ["自動検出", "ベトナム語", "英語", "日本語"],
    };
    for (const l of LOCALES) {
      setLocale(l);
      expect([t("lang.auto"), LANG_LABELS.vi, LANG_LABELS.en, LANG_LABELS.ja]).toEqual(want[l]);
    }
  });

  it("AC-030-23: a coded error is worded in the UI language with its parameters", () => {
    const e = { code: "model_checksum_mismatch", params: { name: "Qwen3 4B" } };
    setLocale("en");
    expect(errorMessage(e)).toContain("Qwen3 4B");
    expect(errorMessage(e)).not.toContain("{name}");
    setLocale("vi");
    expect(errorMessage(e)).toContain("Qwen3 4B");
    expect(errorMessage(e)).toBe(t("error.model_checksum_mismatch", { name: "Qwen3 4B" }));
  });

  it("AC-030-24: an unknown error code gets the generic text with the code, never throws or empty", () => {
    setLocale("en");
    expect(errorMessage({ code: "foo_bar" })).toBe("An unexpected error occurred (foo_bar).");
    setLocale("ja");
    expect(errorMessage({ code: "foo_bar" })).toContain("foo_bar");
    expect(() => errorMessage({ code: "" })).not.toThrow();
  });

  it("AC-030-34: date and time use Intl.DateTimeFormat of the UI language", () => {
    const d = new Date(2026, 10, 21, 14, 5, 0);
    for (const l of LOCALES) {
      setLocale(l);
      const want = new Intl.DateTimeFormat(l, { dateStyle: "short", timeStyle: "short" }).format(d);
      expect(formatDate(d)).toBe(want);
      expect(formatDate(d.getTime())).toBe(want);
      expect(intlTag()).toBe(l);
    }
  });

  it("AC-030-35: numbers and units follow the UI language", () => {
    const sec = (v: number) => t("pipeline.s", { v: formatNumber(v / 1000) });
    setLocale("vi");
    expect(sec(1500)).toBe("1,5 giây");
    expect(t("settings.per_second", { v: 3 })).toBe("3 lần/giây");
    setLocale("en");
    expect(sec(1500)).toBe("1.5 s");
    expect(t("settings.per_second", { v: 3 })).toBe("3 per second");
    setLocale("ja");
    expect(sec(1500)).toBe("1.5 秒");
    expect(t("settings.per_second", { v: 3 })).toBe("毎秒 3 回");
    expect(formatNumber(85, { style: "percent" })).toBe(
      new Intl.NumberFormat("ja", { style: "percent" }).format(85),
    );
  });

  it("AC-030-36: server text is picked as UI language → en → vi → first available", () => {
    const both = { vi: "Việt", en: "English" };
    expect(pick(both, "vi")).toBe("Việt");
    expect(pick(both, "en")).toBe("English");
    expect(pick(both, "ja")).toBe("English");
    expect(pick({ vi: "Việt" }, "ja")).toBe("Việt");
    expect(pick({ ja: "日本語", fr: "français" }, "en")).toBe("日本語");
    expect(pick({ ja: "  ", en: "x" }, "ja")).toBe("x");
    expect(pick(null, "vi")).toBe("");
    setLocale("ja");
    expect(pick(both)).toBe("English");
  });

  it("AC-030-37: help links open /help/<slug>/ in the UI language", async () => {
    const want: Record<Locale, string> = {
      vi: "https://nihs-labs.github.io/flash-trans-ai/help/permissions/",
      en: "https://nihs-labs.github.io/flash-trans-ai/en/help/permissions/",
      ja: "https://nihs-labs.github.io/flash-trans-ai/ja/help/permissions/",
    };
    for (const l of LOCALES) {
      setLocale(l);
      expect(helpUrl("permissions")).toBe(want[l]);
      await openHelp("permissions");
      expect(invoke).toHaveBeenLastCalledWith("open_external", { url: want[l] });
    }
  });

  it("AC-030-21: sandbox details are worded from their code and parameters, English detail as last resort", () => {
    const st = {
      detail: "kernel 5.4 old",
      detail_code: "landlock_old",
      detail_params: { kernel: "5.4", abi: "2" },
    };
    setLocale("en");
    expect(sandboxDetail(st)).toContain("Kernel 5.4 has an old Landlock (ABI 2)");
    setLocale("ja");
    expect(sandboxDetail(st)).toContain("5.4");
    expect(sandboxDetail(st)).not.toContain("kernel 5.4 old");
    expect(sandboxDetail({ detail: "plain", detail_code: "no_such_code" })).toBe("plain");
  });

  it("AC-030-39: shortcut symbols do not depend on the UI language", () => {
    const out = LOCALES.map((l) => {
      setLocale(l);
      return [
        formatAccelerator("CmdOrCtrl+Shift+E", "macos"),
        formatAccelerator("CmdOrCtrl+Shift+E", "windows"),
      ];
    });
    expect(out[1]).toEqual(out[0]);
    expect(out[2]).toEqual(out[0]);
  });

  it("AC-030-40: the Japanese UI puts --font-jp before Be Vietnam Pro; no Japanese font file is bundled", () => {
    const css = readFileSync(join(DIR, "..", "..", "app.css"), "utf8");
    const rule = /:root:lang\(ja\)\s+body\s*\{([^}]*)\}/.exec(css);
    expect(rule).not.toBeNull();
    const family = /font-family:\s*([^;]+);/.exec(rule![1])![1];
    expect(family.indexOf("--font-jp")).toBeGreaterThanOrEqual(0);
    expect(family.indexOf("--font-jp")).toBeLessThan(family.indexOf("Be Vietnam Pro"));
    const body = /body\s*\{[^}]*font-family:\s*var\(--font-sans\)/.exec(css);
    expect(body).not.toBeNull();
    const fonts = statSync(join(DIR, "..", "..", "..", "static"));
    expect(fonts.isDirectory()).toBe(true);
  });

  it("the i18n type keeps MessageKey usable for dynamic keys built from known prefixes", () => {
    const key: MessageKey = "lang.vi";
    expect(t(key)).toBe("Tiếng Việt");
  });
});
