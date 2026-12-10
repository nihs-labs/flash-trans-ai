// Dictionary API, types and helpers (SPEC-014).
import { invoke } from "@tauri-apps/api/core";
import { t } from "./i18n/index.svelte";

export const EVENT_EXPLAIN = "dict://explain";
/** AC-014-21. */
export const MAX_ANALYZE_CHARS = 2000;
export const aiLabel = () => t("dictionary.ai_explanation_may_be_inaccurate");
export const attribution = () => t("dictionary.data_converted_and_extended_by");

export interface Seg {
  text: string;
  ruby?: string;
}

export interface PackMeta {
  version: string;
  built_at: string;
  license: string;
  content_hash: string;
  attribution: string;
  jlpt_words_verified: boolean;
}

export interface AiStatus {
  available: boolean;
  model_id: string | null;
  explainer: boolean;
}

export interface DictStatus {
  installed: boolean;
  meta: PackMeta | null;
  pack_model_id: string | null;
  pack_size_bytes: number | null;
  ai: AiStatus;
  error: string | null;
}

/** Language of the meanings on screen (SPEC-042). */
export type MeaningLang = "vi" | "en";
/** `dictionary.meaning_lang`: `auto` follows the UI language (AC-042-04). */
export type MeaningSetting = "auto" | MeaningLang;
/** Where a meaning came from (AC-042-09..14); `saved` = text kept with a star when the pack is gone. */
export type GlossSrc = "wiktionary" | "ai" | "mt" | "jmdict" | "saved";

export interface Hit {
  id: number;
  headword: string;
  reading: string;
  common: boolean;
  gloss: string;
  gloss_lang: MeaningLang;
  gloss_src: GlossSrc;
}

export interface SearchResult {
  query: string;
  kana: string | null;
  base_form: string | null;
  hits: Hit[];
  multi_word: boolean;
  ms: number;
  /** Matches in the other meaning language when this one found nothing (AC-042-32). */
  other_lang_hits: number;
  /** False for a pack from before SPEC-042 (AC-042-34). */
  en_search_supported: boolean;
}

export interface Sense {
  pos: string[];
  misc: string[];
  glosses: string[];
}

export interface ViSense {
  gloss: string;
  pos: string;
  url: string;
}

/** Machine-translated Vietnamese of one JMdict meaning (SPEC-042). */
export interface MtSense {
  ord: number;
  gloss: string;
}

export interface WordExplanation {
  meaning_vi: string;
  example_ja?: string;
  example_vi?: string;
}

/** A Tatoeba sentence; `id` is its Tatoeba id (for the link). */
export interface ExampleText {
  text: string;
  id: number;
}

export interface Example {
  id: number;
  ja: string;
  furigana: Seg[][];
  vi: ExampleText | null;
  en: ExampleText | null;
}

export interface KanjiBrief {
  literal: string;
  hanviet: string;
  strokes: number | null;
  grade: number | null;
  meaning_vi: { text: string; src: "wiktionary" | "mt" } | null;
  meaning_en: string | null;
}

export interface Entry {
  id: number;
  headword: string;
  reading: string;
  furigana: Seg[];
  kanji_forms: string[];
  readings: string[];
  hanviet: string;
  common: boolean;
  senses: Sense[];
  vi: ViSense[];
  mt: MtSense[];
  ai: WordExplanation | null;
  examples: Example[];
  kanji: KanjiBrief[];
  jlpt: number | null;
  starred: boolean;
}

export interface KanjiDetail {
  literal: string;
  hanviet: string;
  on: string[];
  kun: string[];
  meanings: string[];
  meanings_vi: string[];
  /** Machine-translated meanings (AC-042-24). */
  mt: string[];
  strokes: number | null;
  radical: number | null;
  grade: number | null;
  jlpt_old: number | null;
  words: Hit[];
  stroke_paths: string[];
  starred: boolean;
}

export type PosClass = "noun" | "verb" | "adj" | "adv" | "particle" | "aux" | "symbol" | "other";

export interface Token {
  surface: string;
  start: number;
  reading: string;
  furigana: Seg[];
  base: string;
  pos: PosClass;
  pos_label: string;
  hanviet: string;
  romaji: string;
  entry_id: number | null;
  gloss: string | null;
  gloss_lang: MeaningLang | null;
  gloss_src: GlossSrc | null;
}

export interface WordMeaning {
  i: number;
  meaning: string;
}

export interface GrammarPoint {
  pattern: string;
  explanation: string;
}

export interface SentenceExplanation {
  translation?: string | null;
  words?: WordMeaning[] | null;
  grammar?: GrammarPoint[] | null;
  failed?: string[];
  explainer_missing?: boolean;
}

export interface Analysis {
  text: string;
  truncated: boolean;
  tokens: Token[];
  ms: number;
  ai: SentenceExplanation | null;
}

export interface ExplainEvent {
  req: number;
  target: "word" | "sentence";
  key: string;
  phase: "streaming" | "done" | "error" | "cancelled";
  data: unknown;
  message: string | null;
  /** SPEC-045: `explainer_needs_pause`, `preempted_by_translation`, `model_start_failed`. */
  code?: string | null;
}

// ---- "Gợi ý cách nói" (SPEC-041)

export const EVENT_REWRITE = "dict://rewrite";
/** AC-041-10. */
export const REGISTER_KEY = "dict.rewrite.register";
/** AC-041-08: longest source sentence. */
export const MAX_REWRITE_CHARS = 200;
export const REGISTERS = ["casual", "colleague", "superior", "email", "chat"] as const;
export type Register = (typeof REGISTERS)[number];
export const DEFAULT_REGISTER: Register = "colleague";

export interface RewriteChange {
  from: string;
  to: string;
  note: string;
}

export interface RewriteResult {
  rewrite: string | null;
  explanation: string | null;
  changes: RewriteChange[];
  unchanged: boolean;
  failed: string[];
  model: string;
}

export interface RewriteSupport {
  supported: boolean;
  /** `translate_only` | `disabled` | `blocked` | `no_model` | `model_not_qualified`. */
  reason?: string;
  model?: string;
  suggest?: { id: string; name: string }[];
}

export interface RewriteEvent {
  req: number;
  key: string;
  register: Register;
  lang: string;
  phase: "streaming" | "done" | "error" | "cancelled";
  data?: Partial<RewriteResult> | null;
  /** `explainer_needs_pause`, `preempted_by_translation`, `model_start_failed`, `rewrite_failed`, … */
  code?: string | null;
  message?: string | null;
}

export function loadRegister(): Register {
  try {
    const v = localStorage.getItem(REGISTER_KEY);
    return (REGISTERS as readonly string[]).includes(v ?? "") ? (v as Register) : DEFAULT_REGISTER;
  } catch {
    return DEFAULT_REGISTER;
  }
}

export function saveRegister(r: Register) {
  try {
    localStorage.setItem(REGISTER_KEY, r);
  } catch {
    /* private mode: the tab is just not remembered */
  }
}

export interface Star {
  kind: "word" | "kanji";
  key: string;
  headword: string;
  reading: string;
  /** Text saved when starred; the list shows `gloss`, looked up again (AC-042-37). */
  meaning: string;
  gloss: string;
  gloss_lang: MeaningLang;
  gloss_src: GlossSrc;
}

export interface DataSource {
  id: string;
  name: string;
  author: string;
  license: string;
  license_file: string;
  url: string;
  usage: string;
}

export const dictApi = {
  status: () => invoke<DictStatus>("dict_status"),
  search: (query: string, meaning_lang: MeaningLang, limit = 30) =>
    invoke<SearchResult>("dict_search", { query, limit, meaning_lang }),
  entry: (id: number) => invoke<Entry>("dict_entry", { id }),
  kanji: (literal: string, meaning_lang: MeaningLang) =>
    invoke<KanjiDetail>("dict_kanji", { literal, meaning_lang }),
  analyze: (text: string, meaning_lang: MeaningLang) =>
    invoke<Analysis>("dict_analyze", { text, meaning_lang }),
  /** Returns the request id carried by its `dict://explain` events. */
  explain: (target: "word" | "sentence", key: string) => invoke<number>("dict_explain", { target, key }),
  cancel: () => invoke<void>("dict_cancel"),
  rewriteSupport: () => invoke<RewriteSupport>("dict_rewrite_support"),
  /** Returns the request id carried by its `dict://rewrite` events. */
  rewrite: (sentence: string, register: Register, regenerate: boolean) =>
    invoke<number>("dict_rewrite", { sentence, register, regenerate }),
  rewriteCancel: () => invoke<void>("dict_rewrite_cancel"),
  history: () => invoke<string[]>("dict_history"),
  historyAdd: (query: string) => invoke<void>("dict_history_add", { query }),
  historyRemove: (query: string) => invoke<void>("dict_history_remove", { query }),
  historyClear: () => invoke<void>("dict_history_clear"),
  starWord: (id: number, on: boolean) => invoke<void>("dict_star_word", { id, on }),
  starKanji: (literal: string, on: boolean) => invoke<void>("dict_star_kanji", { literal, on }),
  stars: (meaning_lang: MeaningLang) => invoke<Star[]>("dict_stars", { meaning_lang }),
  sources: () => invoke<DataSource[]>("dict_sources"),
  license: (file: string) => invoke<string>("dict_license", { file }),
};

/** JMdict part-of-speech codes → Vietnamese (AC-014-08). */
const POS_VI: Record<string, string> = {
  get n() {
    return t("dictionary.noun");
  },
  get "n-adv"() {
    return t("dictionary.noun_adverbial");
  },
  get "n-t"() {
    return t("dictionary.temporal_noun");
  },
  get "n-suf"() {
    return t("dictionary.noun_suffix");
  },
  get "n-pref"() {
    return t("dictionary.noun_prefix");
  },
  get "n-pr"() {
    return t("dictionary.proper_noun");
  },
  get pn() {
    return t("dictionary.pronoun");
  },
  get vs() {
    return t("dictionary.verb");
  },
  get "vs-i"() {
    return t("dictionary.verb");
  },
  get "vs-s"() {
    return t("dictionary.verb");
  },
  get "vs-c"() {
    return t("dictionary.verb_2");
  },
  get vt() {
    return t("dictionary.transitive_verb");
  },
  get vi() {
    return t("dictionary.intransitive_verb");
  },
  get v1() {
    return t("dictionary.verb_group_2");
  },
  get "v1-s"() {
    return t("dictionary.verb_group_2");
  },
  get vk() {
    return t("dictionary.verb_3");
  },
  get vz() {
    return t("dictionary.verb_4");
  },
  get "adj-i"() {
    return t("dictionary.adjective");
  },
  get "adj-ix"() {
    return t("dictionary.adjective");
  },
  get "adj-na"() {
    return t("dictionary.adjective_2");
  },
  get "adj-no"() {
    return t("dictionary.noun_used_with");
  },
  get "adj-pn"() {
    return t("dictionary.pre_noun_adjectival");
  },
  get "adj-t"() {
    return t("dictionary.adjective_3");
  },
  get "adj-f"() {
    return t("dictionary.noun_modifier");
  },
  get adv() {
    return t("dictionary.adverb");
  },
  get "adv-to"() {
    return t("dictionary.adverb_with");
  },
  get prt() {
    return t("dictionary.particle");
  },
  get "aux-v"() {
    return t("dictionary.auxiliary_verb");
  },
  get "aux-adj"() {
    return t("dictionary.auxiliary_adjective");
  },
  get aux() {
    return t("dictionary.auxiliary");
  },
  get cop() {
    return t("dictionary.copula");
  },
  get conj() {
    return t("dictionary.conjunction");
  },
  get int() {
    return t("dictionary.interjection");
  },
  get exp() {
    return t("dictionary.expression");
  },
  get pref() {
    return t("dictionary.prefix");
  },
  get suf() {
    return t("dictionary.suffix");
  },
  get ctr() {
    return t("dictionary.counter");
  },
  get num() {
    return t("dictionary.numeral");
  },
  get unc() {
    return t("dictionary.unclassified");
  },
};

export function posLabel(code: string): string {
  if (POS_VI[code]) return POS_VI[code];
  if (/^v5/.test(code)) return t("dictionary.verb_group_1");
  if (/^v2|^v4/.test(code)) return t("dictionary.archaic_verb");
  return code;
}

/** Distinct Vietnamese labels for a list of codes (transitivity folded in). */
export function posLabels(codes: string[]): string[] {
  const out: string[] = [];
  for (const c of codes) {
    const l = posLabel(c);
    if (!out.includes(l)) out.push(l);
  }
  return out;
}

export const tatoebaUrl = (id: number) => `https://tatoeba.org/vi/sentences/show/${id}`;

// ---------------------------------------------------------------- meaning language (SPEC-042)

/**
 * The language of meanings to show (AC-042-04). `auto` follows the UI
 * language `uiLang`; with a Japanese UI it follows the translation target
 * (there are no Japanese meanings, so a `ja` target gives English). Without a
 * UI language (settings not loaded) it is Vietnamese.
 */
export function resolveMeaningLang(
  setting: MeaningSetting | undefined,
  uiLang: string | null | undefined,
  translateTarget: string | null | undefined,
): MeaningLang {
  if (setting === "vi" || setting === "en") return setting;
  if (!uiLang || uiLang === "vi") return "vi";
  if (uiLang === "ja") return translateTarget === "vi" ? "vi" : "en";
  return "en";
}

/** One line of the meaning list of a word (AC-042-15..17, 20). */
export interface SenseLine {
  text: string;
  lang: MeaningLang;
  src: "wiktionary" | "mt" | "jmdict";
  /** Part of speech, already in words. */
  pos: string;
  /** Link to the source entry (Wiktionary). */
  url?: string;
}

/**
 * The meanings of `entry` for `lang`, in display order.
 * - `en`: JMdict's glosses only.
 * - `vi`: Wiktionary first, then the JMdict senses in their order — the
 *   machine translation where there is one, else the English gloss (marked
 *   `en` so the UI labels it).
 */
export function pickSenses(entry: Entry, lang: MeaningLang): SenseLine[] {
  const jm = (i: number): SenseLine => ({
    text: entry.senses[i].glosses.join("; "),
    lang: "en",
    src: "jmdict",
    pos: posLabels(entry.senses[i].pos).join(", "),
  });
  if (lang === "en") return entry.senses.map((_, i) => jm(i));
  const out: SenseLine[] = entry.vi.map((v) => ({
    text: v.gloss,
    lang: "vi",
    src: "wiktionary",
    pos: v.pos,
    url: v.url,
  }));
  entry.senses.forEach((s, i) => {
    const m = entry.mt.find((x) => x.ord === i);
    out.push(m ? { text: m.gloss, lang: "vi", src: "mt", pos: posLabels(s.pos).join(", ") } : jm(i));
  });
  return out;
}

// ---------------------------------------------------------------- toggles (AC-014-20)

export interface Toggles {
  furigana: boolean;
  hanviet: boolean;
  romaji: boolean;
}

const TOGGLES_KEY = "flashtrans.dict.toggles";
export const DEFAULT_TOGGLES: Toggles = { furigana: true, hanviet: true, romaji: false };

export function loadToggles(): Toggles {
  try {
    const raw = localStorage.getItem(TOGGLES_KEY);
    if (raw) return { ...DEFAULT_TOGGLES, ...JSON.parse(raw) };
  } catch {
    /* storage unavailable */
  }
  return { ...DEFAULT_TOGGLES };
}

export function saveToggles(t: Toggles) {
  try {
    localStorage.setItem(TOGGLES_KEY, JSON.stringify(t));
  } catch {
    /* storage unavailable */
  }
}

export function errorText(e: unknown): string {
  if (
    e &&
    typeof e === "object" &&
    "message" in e &&
    typeof (e as { message: unknown }).message === "string"
  ) {
    return (e as { message: string }).message;
  }
  if (e && typeof e === "object" && "code" in e) {
    const code = (e as { code: string }).code;
    if (code === "not_installed") return t("dictionary.dictionary_pack_not_installed");
    if (code === "not_found") return t("dictionary.not_found");
  }
  return String(e);
}
