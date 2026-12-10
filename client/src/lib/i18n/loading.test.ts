// SPEC-030 §4.8: the string set of a language is loaded on demand (AC-030-47..53), the renamed
// "Read text only" keys (AC-030-55 / 56) and the size of the built chunks (NFR-030-02).
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  __clearBundles,
  __registerBundles,
  __resetLocale,
  applyUiLanguage,
  getLocale,
  initLocale,
  loadLocale,
  LOCALE_STORAGE_KEY,
  setLocale,
  switchLocale,
  t,
  type Locale,
} from "./index.svelte";
import { uiLanguageOptions } from "./ui-language";
import vi_ from "./locales/vi.json";
import en_ from "./locales/en.json";
import ja_ from "./locales/ja.json";

type Bundle = Record<string, string | boolean>;
const SETS: Record<Locale, Bundle> = { vi: vi_, en: en_, ja: ja_ };
const CLIENT = join(__dirname, "..", "..", "..");

/** A fake loader that counts calls and answers from `behaviour`. */
function fakeLoader(behaviour: (l: Locale) => Promise<Bundle> = (l) => Promise.resolve(SETS[l])) {
  const calls: Locale[] = [];
  const fn = vi.fn((l: Locale) => {
    calls.push(l);
    return behaviour(l);
  });
  return { fn, calls };
}

/** Empty cache, the fake loader in place, and (optionally) the `vi` set already loaded. */
function install(fn: (l: Locale) => Promise<Bundle>, preloaded: Locale[] = []) {
  __clearBundles(fn);
  const sets = {} as Record<Locale, Bundle>;
  for (const l of preloaded) sets[l] = SETS[l];
  __registerBundles(sets);
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("loading string sets (SPEC-030 §6.1)", () => {
  it("AC-030-53: with the setup's registered sets, t() and setLocale are synchronous", () => {
    expect(t("tray.quit")).toBe(vi_["tray.quit"]);
    setLocale("en");
    expect(t("tray.quit")).toBe(en_["tray.quit"]);
    setLocale("ja");
    expect(t("tray.quit")).toBe(ja_["tray.quit"]);
    setLocale("qps");
    expect(t("tray.quit")).toBe(`⟦${en_["tray.quit"]}⟧`);
  });

  it("AC-030-47: switchLocale loads once and changes language only after the set arrived", async () => {
    let release: (b: Bundle) => void = () => {};
    const { fn, calls } = fakeLoader(() => new Promise((r) => (release = r)));
    install(fn, ["vi"]);
    const done = switchLocale("ja");
    await Promise.resolve();
    expect(calls).toEqual(["ja"]);
    expect(getLocale()).toBe("vi");
    expect(document.documentElement.lang).toBe("vi");
    expect(t("tray.quit")).toBe(vi_["tray.quit"]);
    release(ja_);
    await done;
    expect(getLocale()).toBe("ja");
    expect(document.documentElement.lang).toBe("ja");
    expect(t("tray.quit")).toBe(ja_["tray.quit"]);
  });

  it("AC-030-47: two calls at the same time share one import (qps uses the en set)", async () => {
    const { fn } = fakeLoader();
    install(fn);
    await Promise.all([loadLocale("en"), loadLocale("en"), loadLocale("qps")]);
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it("AC-030-48: a language that was loaded is not loaded again", async () => {
    const { fn, calls } = fakeLoader();
    install(fn);
    await switchLocale("vi");
    await switchLocale("ja");
    await switchLocale("vi");
    expect(calls).toEqual(["vi", "ja"]);
    await switchLocale("ja");
    expect(calls).toEqual(["vi", "ja"]);
    expect(getLocale()).toBe("ja");
    expect(t("tray.quit")).toBe(ja_["tray.quit"]);
  });

  it("AC-030-49: the Beta label is known without the ja set", async () => {
    const { fn, calls } = fakeLoader();
    install(fn);
    await loadLocale("vi");
    vi.stubGlobal("__FLASHTRANS_JA_REVIEWED__", false);
    expect(uiLanguageOptions()[2].badge).toBe("Beta");
    expect(calls).toEqual(["vi"]);
  });

  it("AC-030-51: a failed switch from settings://changed keeps the language, warns once, and the next one retries", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    let fail = true;
    const { fn } = fakeLoader((l) => (fail ? Promise.reject(new Error("x")) : Promise.resolve(SETS[l])));
    install(fn, ["vi"]);
    applyUiLanguage("en");
    await new Promise((r) => setTimeout(r, 5));
    expect(getLocale()).toBe("vi");
    expect(document.documentElement.lang).toBe("vi");
    expect(warn).toHaveBeenCalledTimes(1);
    fail = false;
    applyUiLanguage("en");
    await new Promise((r) => setTimeout(r, 5));
    expect(getLocale()).toBe("en");
    expect(fn).toHaveBeenCalledTimes(2);
  });

  it("AC-030-52: startup tries ja, then en, then vi and uses the first that loads", async () => {
    localStorage.setItem(LOCALE_STORAGE_KEY, "ja");
    const { fn, calls } = fakeLoader((l) =>
      l === "vi" ? Promise.resolve(vi_) : Promise.reject(new Error("x")),
    );
    install(fn);
    setLocale("ja");
    await initLocale();
    expect(calls).toEqual(["ja", "en", "vi"]);
    expect(getLocale()).toBe("vi");
    expect(document.documentElement.lang).toBe("vi");
    localStorage.clear();
  });

  it("AC-030-52: when all three fail the window still renders (keys) and one console.error is logged", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { fn } = fakeLoader(() => Promise.reject(new Error("x")));
    install(fn);
    await expect(initLocale()).resolves.toBeUndefined();
    expect(error).toHaveBeenCalledTimes(1);
    expect(t("tray.quit")).toBe("tray.quit");
  });

  it("AC-030-32: t() never loads a set; a fallback set that is not loaded counts as missing", () => {
    const { fn } = fakeLoader();
    install(fn, ["vi"]);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    setLocale("ja");
    expect(t("tray.quit")).toBe(vi_["tray.quit"]);
    expect(fn).not.toHaveBeenCalled();
    __resetLocale("vi");
  });
});

describe("renamed read-text-only keys (SPEC-030 §6.2)", () => {
  /** The values the ten keys had before the rename (they must not change). */
  const VALUES: Record<Locale, Record<string, string>> = {
    vi: {
      "ocr_only.title": "Chỉ đọc chữ (không dịch)",
      "ocr_only.desc": "Chỉ nhận dạng chữ trong vùng, không chạy model dịch.",
      "ocr_only.shortcut": "Bật / tắt chỉ đọc chữ",
      "ocr_only.no_context": "Chế độ chỉ đọc chữ không dùng ngữ cảnh.",
      "ocr_only.use": "Dùng Chỉ đọc chữ",
      "ocr_only.not_overlay": "Không dùng khi Chỉ đọc chữ",
      "ocr_only.hint": "Chỉ cần đọc chữ? Bạn có thể bỏ qua model dịch và bật Chỉ đọc chữ sau.",
      "tray.ocr_only": "Chỉ đọc chữ",
      "tray.status.ocr_only": " · chỉ đọc chữ",
      "toast.ocr_only_copy": "Chế độ chỉ đọc chữ — dùng Chép gốc",
    },
    en: {
      "ocr_only.title": "Read text only (no translation)",
      "ocr_only.desc": "Recognizes text in the region only; no translation.",
      "ocr_only.shortcut": "Read text only: on / off",
      "ocr_only.no_context": "No context in Read text only.",
      "ocr_only.use": "Use Read text only",
      "ocr_only.not_overlay": "Not used with Read text only",
      "ocr_only.hint": "Only need the text? Skip the translation model; turn on Read text only later.",
      "tray.ocr_only": "Read text only",
      "tray.status.ocr_only": " · text only",
      "toast.ocr_only_copy": "Text-only mode — use Copy original",
    },
    ja: {
      "ocr_only.title": "文字認識のみ（翻訳なし）",
      "ocr_only.desc": "領域の文字認識のみ（翻訳なし）",
      "ocr_only.shortcut": "文字認識のみ切替",
      "ocr_only.no_context": "文字認識のみは文脈なし。",
      "ocr_only.use": "文字認識のみ使用",
      "ocr_only.not_overlay": "文字認識のみでは未使用",
      "ocr_only.hint": "文字だけなら翻訳モデルは不要。後で「文字認識のみ」をオン。",
      "tray.ocr_only": "文字認識のみ",
      "tray.status.ocr_only": " · 文字認識のみ",
      "toast.ocr_only_copy": "文字認識のみ。「原文をコピー」を使用",
    },
  };
  const OLD_KEYS = [
    "oo.title",
    "oo.desc",
    "oo.shortcut",
    "oo.no_context",
    "oo.use",
    "oo.not_overlay",
    "oo.hint",
    "tray.oo",
    "tray.status.oo",
    "toast.oo_copy",
  ];

  it("AC-030-55: no old key is left; the ten new keys keep the old values in every language", () => {
    for (const l of ["vi", "en", "ja"] as const) {
      const keys = Object.keys(SETS[l]);
      expect(keys.filter((k) => k.startsWith("oo."))).toEqual([]);
      for (const k of OLD_KEYS) expect(keys).not.toContain(k);
      for (const [k, v] of Object.entries(VALUES[l])) expect(SETS[l][k]).toBe(v);
    }
  });

  function walk(dir: string, out: string[] = []): string[] {
    for (const name of readdirSync(dir)) {
      if (["node_modules", "target", "locales"].includes(name)) continue;
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p, out);
      else if (/\.(svelte|ts|rs|snap)$/.test(name)) out.push(p);
    }
    return out;
  }

  it("AC-030-56: no source file refers to an old key or to the old toast code", () => {
    const names = OLD_KEYS.map((k) => k.replace(/\./g, "\\.")).concat("oo_copy");
    const old = new RegExp(`(^|[^A-Za-z0-9_.])(${names.join("|")})($|[^A-Za-z0-9_])`);
    const files = [...walk(join(CLIENT, "src")), ...walk(join(CLIENT, "src-tauri", "src"))].filter(
      (f) => !f.endsWith("loading.test.ts"),
    );
    const hits = files.filter((f) => old.test(readFileSync(f, "utf8"))).map((f) => relative(CLIENT, f));
    expect(hits).toEqual([]);
    const copy = readFileSync(join(CLIENT, "src-tauri", "src", "copy.rs"), "utf8");
    expect(copy).toContain('"ocr_only_copy"');
  });
});

describe("built string chunks (NFR-030-02)", () => {
  const BUILD = join(CLIENT, "build");
  const AUTO = { vi: vi_["lang.auto"], en: en_["lang.auto"], ja: ja_["lang.auto"] } as Record<Locale, string>;

  function files(dir: string, ext: RegExp, out: string[] = []): string[] {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) files(p, ext, out);
      else if (ext.test(name)) out.push(p);
    }
    return out;
  }

  it("NFR-030-02: one chunk per language (each at most 100 KB), none in the startup chunks, no new font", () => {
    expect(existsSync(BUILD), "run `pnpm build` first (test:all does)").toBe(true);
    const js = files(join(BUILD, "_app"), /\.js$/);
    const text = new Map(js.map((f) => [f, readFileSync(f, "utf8")]));
    // (a) exactly one chunk per language, within 100 KB.
    for (const l of ["vi", "en", "ja"] as const) {
      const hit = js.filter((f) => text.get(f)?.includes(AUTO[l]));
      expect(hit, `chunk of ${l}`).toHaveLength(1);
      expect(statSync(hit[0]).size, `size of ${l} chunk`).toBeLessThanOrEqual(100 * 1000);
    }
    // (b) the entry and what it imports statically carry no string set.
    const entry = js.filter((f) => /[\\/]entry[\\/](start|app)\./.test(f));
    expect(entry.length).toBeGreaterThan(0);
    const seen = new Set<string>();
    const queue = [...entry];
    while (queue.length) {
      const f = queue.pop() as string;
      if (seen.has(f)) continue;
      seen.add(f);
      for (const m of (text.get(f) ?? "").matchAll(
        /(?:(?:import|export)[^"'();]*?from\s*|\bimport\s*)["']([^"']+\.js)["']/g,
      )) {
        const target = join(f, "..", m[1]);
        if (text.has(target)) queue.push(target);
      }
    }
    expect(seen.size).toBeGreaterThan(entry.length);
    for (const f of seen) {
      for (const l of ["vi", "en", "ja"] as const) {
        expect(text.get(f)?.includes(AUTO[l]), `${relative(BUILD, f)} holds the ${l} strings`).toBe(false);
      }
    }
    // (c) no font beyond Be Vietnam Pro.
    const fonts = files(BUILD, /\.(woff2?|ttf|otf)$/).map((f) => f.split(/[\\/]/).pop() as string);
    expect(fonts.filter((n) => !n.startsWith("be-vietnam-pro-"))).toEqual([]);
  });
});
