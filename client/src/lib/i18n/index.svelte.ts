// App UI language (SPEC-030): string sets loaded per language, `t()`, locale state and formatters.
// No i18n library (SPEC-030 Q4): small, keys typed from the `vi` file. Each set is its own chunk
// and only the language in use is fetched (NFR-030-02, §6.1).
import type vi from "./locales/vi.json";

export type Locale = "vi" | "en" | "ja";
/** `qps` is test-only: every value is the `en` value wrapped in ⟦…⟧. */
export type AnyLocale = Locale | "qps";
export const LOCALES: readonly Locale[] = ["vi", "en", "ja"];
export const LOCALE_STORAGE_KEY = "ft.ui_language";

type PluralSuffix = "zero" | "one" | "two" | "few" | "many" | "other";
type StripPlural<K extends string> = K extends `${infer B}.${PluralSuffix}` ? B : K;
/** Every key of the `vi` set (plural keys appear without their `.one` / `.other` suffix). */
export type MessageKey = StripPlural<keyof typeof vi & string>;
export type Params = Record<string, string | number | null | undefined>;

type Bundle = Record<string, string | boolean>;
type BundleLoader = (l: Locale) => Promise<Bundle>;

/** Build-time `_meta.reviewed` of `ja.json` (vite `define`), so the "Beta" label needs no `ja` chunk. */
declare const __FLASHTRANS_JA_REVIEWED__: boolean;

const FILES = import.meta.glob<Bundle>("./locales/*.json", { import: "default" });
const chunkLoader: BundleLoader = (l) => {
  const load = FILES[`./locales/${l}.json`];
  return load ? load() : Promise.reject(new Error(`no string set for ${l}`));
};
let loader: BundleLoader = chunkLoader;
/** Loaded sets per language, and the loads still in flight (two calls share one `import()`). */
// Plain caches on purpose: a set is always loaded before `state.current` changes, which is what is reactive.
// eslint-disable-next-line svelte/prefer-svelte-reactivity
const loaded = new Map<Locale, Bundle>();
// eslint-disable-next-line svelte/prefer-svelte-reactivity
const pending = new Map<Locale, Promise<Bundle>>();
const PSEUDO_OPEN = "⟦";
const PSEUDO_CLOSE = "⟧";

/** Locale tag of the OS / webview → UI language (SPEC-030 Q1, mirrors the Rust mapper). */
export function localeFromTag(tag: string | null | undefined): Locale {
  const primary = (tag ?? "")
    .split(/[-_.@]/)[0]
    .trim()
    .toLowerCase();
  return primary === "vi" ? "vi" : primary === "ja" ? "ja" : "en";
}

function isLocale(v: unknown): v is Locale {
  return v === "vi" || v === "en" || v === "ja";
}

function readCache(): AnyLocale | null {
  try {
    const v = typeof localStorage === "undefined" ? null : localStorage.getItem(LOCALE_STORAGE_KEY);
    return isLocale(v) || v === "qps" ? v : null;
  } catch {
    return null;
  }
}

function initialLocale(): AnyLocale {
  // Settings arrive asynchronously; the last known value (shared by every window of the app)
  // and the webview language avoid a flash of the wrong language (AC-030-12).
  return readCache() ?? localeFromTag(typeof navigator === "undefined" ? "" : navigator.language);
}

class LocaleState {
  // The cached / webview language; `<html lang>` follows only once its set is loaded (`initLocale`).
  current = $state<AnyLocale>(initialLocale());
  // Bumped whenever a set is loaded, so text rendered before it arrived (keys) is drawn again.
  loads = $state(0);
}
const state = new LocaleState();
let switchSeq = 0;

const warned: Record<string, true> = {};

function applyToDocument(l: AnyLocale) {
  if (typeof document !== "undefined") document.documentElement.lang = l === "qps" ? "en" : l;
}

export function getLocale(): AnyLocale {
  return state.current;
}

/** The set to load for a language (`qps` is the `en` set wrapped). */
const setOf = (l: AnyLocale): Locale => (l === "qps" ? "en" : l);

/** Loads the string set of `l` once; a failed load is forgotten so the next call retries (AC-030-51). */
export function loadLocale(l: AnyLocale): Promise<void> {
  const key = setOf(l);
  if (loaded.has(key)) return Promise.resolve();
  let p = pending.get(key);
  if (!p) {
    p = loader(key).then(
      (b) => {
        loaded.set(key, b);
        state.loads++;
        pending.delete(key);
        return b;
      },
      (e: unknown) => {
        pending.delete(key);
        throw e;
      },
    );
    pending.set(key, p);
  }
  return p.then(() => undefined);
}

function persist(l: AnyLocale) {
  try {
    if (typeof localStorage !== "undefined") localStorage.setItem(LOCALE_STORAGE_KEY, l);
  } catch {
    /* storage unavailable: the next window falls back to the webview language */
  }
}

/** Switches the UI language everywhere that reads `t()` (reactive) and sets `<html lang>`.
 * Synchronous: call it only once the set of `l` is loaded (`switchLocale` does that). */
export function setLocale(l: AnyLocale) {
  state.current = l;
  applyToDocument(l);
  persist(l);
}

/** Loads the set of `l`, then switches: nothing changes while the load is pending or when it fails. */
export function switchLocale(l: AnyLocale): Promise<void> {
  const seq = ++switchSeq;
  if (loaded.has(setOf(l))) {
    setLocale(l);
    return Promise.resolve();
  }
  return loadLocale(l).then(() => {
    // A newer switch was asked for meanwhile: let that one win.
    if (seq === switchSeq) setLocale(l);
  });
}

/** Startup (root layout `load`): the cached / webview language, else `en`, else `vi` (AC-030-52). */
export async function initLocale(): Promise<void> {
  const first = state.current;
  const order: AnyLocale[] = [first, "en", "vi"];
  for (const l of order.filter((x, i) => order.indexOf(x) === i)) {
    try {
      await loadLocale(l);
      state.current = l;
      applyToDocument(l);
      return;
    } catch {
      /* try the next one */
    }
  }
  console.error("[i18n] no string set could be loaded");
  applyToDocument(first);
}

/** Applies `appearance.ui_language` from a settings payload; unknown values are ignored. */
export function applyUiLanguage(value: unknown) {
  // `qps` is the test pseudo-locale; the backend only ever sends vi / en / ja.
  if (isLocale(value) || value === "qps") {
    switchLocale(value).catch((e: unknown) => {
      console.warn(`[i18n] could not load the "${value}" strings; keeping the current language`, e);
    });
  }
}

/** Intl tag of a locale. */
export function intlTag(l: AnyLocale = state.current): string {
  return l === "qps" ? "en" : l;
}

function interpolate(text: string, params?: Params): string {
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (m, name: string) => (name in params ? String(params[name] ?? "") : m));
}

function lookup(l: Locale, key: string, params?: Params): string | undefined {
  void state.loads; // reactive dependency on "a set was loaded"
  const bundle = loaded.get(l);
  if (!bundle) return undefined;
  const count = params?.count;
  if (count !== undefined) {
    const rule = typeof count === "number" ? new Intl.PluralRules(l).select(count) : "other";
    const v = bundle[`${key}.${rule}`] ?? bundle[`${key}.other`];
    if (typeof v === "string") return v;
  }
  const v = bundle[key];
  return typeof v === "string" ? v : undefined;
}

function warnMissing(l: Locale, key: string) {
  const id = `${l}:${key}`;
  if (warned[id]) return;
  warned[id] = true;
  console.warn(`[i18n] missing key "${key}" for locale "${l}"`);
}

/** Resolves `key` for the current UI language (AC-030-32: locale → en → vi → the key itself). */
export function t(key: MessageKey, params?: Params): string {
  return translate(state.current, key, params);
}

/** Same as `t` for a given locale (also used with the pseudo-locale and by tests). */
export function translate(l: AnyLocale, key: string, params?: Params): string {
  if (l === "qps") {
    const base = lookup("en", key, params) ?? lookup("vi", key, params) ?? key;
    return `${PSEUDO_OPEN}${interpolate(base, params)}${PSEUDO_CLOSE}`;
  }
  const hit = lookup(l, key, params);
  if (hit !== undefined) return interpolate(hit, params);
  warnMissing(l, key);
  const fallback = lookup("en", key, params) ?? lookup("vi", key, params);
  return fallback === undefined ? key : interpolate(fallback, params);
}

/** True when `key` exists in the loaded string sets (used for codes that come from Rust). */
export function hasKey(key: string): key is MessageKey {
  void state.loads;
  // The sets share one key set (AC-030-27), so any loaded set answers.
  const b = loaded.get(setOf(state.current)) ?? loaded.get("vi") ?? loaded.get("en") ?? loaded.get("ja");
  return !!b && (key in b || `${key}.other` in b);
}

/** `true` once a person who reads Japanese has reviewed `ja.json` (SPEC-030 Q13, AC-030-44). */
export function japaneseReviewed(): boolean {
  return typeof __FLASHTRANS_JA_REVIEWED__ !== "undefined" && __FLASHTRANS_JA_REVIEWED__ === true;
}

/** Date + time in the UI language (AC-030-34). */
export function formatDate(value: number | Date): string {
  return new Intl.DateTimeFormat(intlTag(), { dateStyle: "short", timeStyle: "short" }).format(value);
}

/** Number in the UI language (AC-030-35). */
export function formatNumber(n: number, options?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(intlTag(), options).format(n);
}

/** Name of a translation language, written in the UI language (AC-030-17). */
export function langName(code: "auto" | "vi" | "en" | "ja"): string {
  return t(`lang.${code}` as MessageKey);
}

/** Test helper: back to the default state (the loaded sets stay). */
export function __resetLocale(l: AnyLocale = "vi") {
  for (const id of Object.keys(warned)) delete warned[id];
  switchSeq++;
  setLocale(l);
}

/** Test helper: registers sets as already loaded (`vitest.setup.ts`, so `t()` stays synchronous). */
export function __registerBundles(sets: Partial<Record<Locale, Bundle>>) {
  for (const l of LOCALES) if (sets[l]) loaded.set(l, sets[l]);
  state.loads++;
}

/** Test helper: forgets every loaded set and load in flight; `fake` replaces the chunk loader. */
export function __clearBundles(fake?: BundleLoader) {
  loaded.clear();
  pending.clear();
  loader = fake ?? chunkLoader;
}

/** Locale sets that are loaded, for tests (mutable on purpose). */
export const MESSAGE_BUNDLES = {
  get vi() {
    return loaded.get("vi") ?? {};
  },
  get en() {
    return loaded.get("en") ?? {};
  },
  get ja() {
    return loaded.get("ja") ?? {};
  },
} as Record<Locale, Bundle>;
