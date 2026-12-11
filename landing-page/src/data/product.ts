// Single source of product facts (SPEC-016 AC-016-10, AC-016-13, AC-016-26).
// Pages, JSON-LD, /facts and llms.txt all read from here so they never disagree.

import catalog from "./model-catalog.json";
import type { Lang } from "../i18n/langs";
import { shortcut } from "./shortcuts";
import { repoUrl } from "./downloads";

export type Localized<T = string> = Record<Lang, T>;

interface CatalogModel {
  id: string;
  name: string;
  kind: "ocr" | "translate";
  ram_required_mb: number;
  files: { size: number }[];
  license: string;
  recommended_for: string[];
}

const MODELS = (catalog as { models: CatalogModel[] }).models;

/** A model from the in-app catalog (src/data/model-catalog.json, a copy of the app catalog — repo-tools/shared-files.json). */
export function catalogModel(id: string): CatalogModel {
  const m = MODELS.find((x) => x.id === id);
  if (!m) throw new Error(`model ${id} is not in the app catalog`);
  return m;
}

export const translationModels = MODELS.filter((m) => m.kind === "translate");
export const ocrModels = MODELS.filter((m) => m.kind === "ocr");

/** "2000" MB → "2 GB" / "3,5 GB" (vi uses a decimal comma). */
export function gb(mb: number, lang: Lang): string {
  const v = Math.round((mb / 1000) * 10) / 10;
  const s = lang === "vi" ? String(v).replace(".", ",") : String(v);
  return `${s} GB`;
}

/** Download size of all files of a model, in MB (1 MB = 10^6 bytes, like `gb`). */
export function downloadMb(m: Pick<CatalogModel, "files">): number {
  return m.files.reduce((sum, f) => sum + f.size, 0) / 1_000_000;
}

/** Supported OS versions — declared once; every OS text on the site is built from this. */
export const osVersions = {
  minimum: { macos: "13", windows: "10", linux: "22.04" },
  recommended: { macos: "14", windows: "11", linux: "24.04" },
} as const;
const OSV = osVersions;

export const product = {
  /** The one product name used everywhere (AC-016-13). */
  name: "FlashTransAI",
  /** Wordmark = "FlashTrans" + orange "AI" badge (SPEC-011). */
  wordmark: { text: "FlashTrans", badge: "AI" },
  /** The one canonical description sentence (AC-016-13). */
  description: {
    vi: "FlashTransAI là ứng dụng máy tính miễn phí dịch bất kỳ vùng nào trên màn hình giữa tiếng Việt, tiếng Anh và tiếng Nhật, chạy AI offline ngay trên máy.",
    en: "FlashTransAI is a free desktop app that translates any region of your screen between Vietnamese, English and Japanese, using AI that runs offline on your computer.",
    ja: "FlashTransAI は、画面の任意の領域をベトナム語・英語・日本語の間で翻訳する無料のデスクトップアプリです。AI はオフラインでパソコン上で動作します。",
  } satisfies Localized,
  /** Main use case (SPEC-016 §1.1, AC-016-40): IT documents, no speed promise, no media words. */
  primaryUse: {
    vi: "Dùng chính để đọc tài liệu kỹ thuật tiếng Nhật, tiếng Anh trong dự án IT — đặc tả, file thiết kế, màn hình hệ thống, log lỗi — ngay trên máy, không gửi nội dung đi đâu.",
    en: "Mainly used to read Japanese and English technical documents in IT projects — specifications, design files, system screens, error logs — right on your computer, without sending any content anywhere.",
    ja: "主に IT プロジェクトの日本語・英語の技術資料 — 仕様書、設計書、システム画面、エラーログ — を、内容を外部に送らずパソコン上で読むために使います。",
  } satisfies Localized,
  /**
   * The one honest sentence about speed (SPEC-016 AC-016-36, AC-016-45). No digits, quotes or
   * ellipsis (Astro smartypants rewrites them in Markdown), no promise words. Shown wherever a
   * promotional page still mentions movies, subtitles or games.
   */
  latencyNote: {
    vi: "Bản dịch hiện ra sau khi chữ xuất hiện một lúc, tuỳ máy và model, nên hợp nhất với chữ đứng yên như tài liệu, hộp thoại game chờ bấm phím hoặc video đã tạm dừng; phụ đề phim đổi nhanh có thể đổi trước khi bản dịch kịp hiện.",
    en: "The translation appears a little while after the text does, depending on your computer and model, so it suits text that stays still, such as documents, game dialogue boxes that wait for a key press or a paused video; subtitles in a fast-moving movie may change before the translation can appear.",
    ja: "翻訳は文字が表示されてから少し時間をおいて表示されます。かかる時間はパソコンとモデルによって変わるため、文書、キー入力を待つゲームの会話ウィンドウ、一時停止した動画のように動かない文字に向いています。映画の字幕のように素早く切り替わる文字では、翻訳が表示される前に字幕が変わることがあります。",
  } satisfies Localized,
  developer: "FlashTransAI",
  /** Public source repository (one declaration, in downloads.json). */
  repository: repoUrl,
  /** Date the product facts were last reviewed (shown on /facts and in llms.txt). */
  updated: "2026-11-20",
  price: { amount: "0", currency: "USD" },
  applicationCategory: "UtilitiesApplication",
  applicationSubCategory: "Translation",
  languages: ["vi", "en", "ja"] as const,
  platforms: ["macos", "windows", "linux"] as const,
  operatingSystems: `macOS ${OSV.minimum.macos}+, Windows ${OSV.minimum.windows} (64-bit)+, Linux (Ubuntu ${OSV.minimum.linux}+, X11)`,
  /** Default global shortcut to select a region. */
  hotkey: { mac: shortcut("select_region").mac, other: shortcut("select_region").other },
};

export type Tier = "minimum" | "recommended";

/** Hardware requirements (AC-016-26). RAM per model comes from the app catalog. */
export const requirements = {
  minimum: {
    model: catalogModel("qwen3-1.7b-q4km"),
    ramGb: 8,
    diskGb: 3,
    os: {
      vi: `macOS ${OSV.minimum.macos} · Windows ${OSV.minimum.windows} (64-bit) · Ubuntu ${OSV.minimum.linux} (X11)`,
      en: `macOS ${OSV.minimum.macos} · Windows ${OSV.minimum.windows} (64-bit) · Ubuntu ${OSV.minimum.linux} (X11)`,
      ja: `macOS ${OSV.minimum.macos} · Windows ${OSV.minimum.windows}（64 ビット）· Ubuntu ${OSV.minimum.linux}（X11）`,
    },
    cpu: {
      vi: "4 nhân 64-bit (Intel / AMD có AVX2, hoặc Apple Silicon)",
      en: "4-core 64-bit (Intel / AMD with AVX2, or Apple Silicon)",
      ja: "4 コア 64 ビット（AVX2 対応の Intel / AMD、または Apple Silicon）",
    },
    cpuShort: "4-core 64-bit CPU (x86-64 with AVX2, or Apple Silicon)",
  },
  recommended: {
    model: catalogModel("qwen3-4b-2507-q4km"),
    altModel: catalogModel("translategemma-4b-q4km"),
    ramGb: 16,
    diskGb: 6,
    os: {
      vi: `macOS ${OSV.recommended.macos} trở lên · Windows ${OSV.recommended.windows} · Ubuntu ${OSV.recommended.linux}`,
      en: `macOS ${OSV.recommended.macos} or later · Windows ${OSV.recommended.windows} · Ubuntu ${OSV.recommended.linux}`,
      ja: `macOS ${OSV.recommended.macos} 以降 · Windows ${OSV.recommended.windows} · Ubuntu ${OSV.recommended.linux}`,
    },
    cpu: {
      vi: "Apple M1 trở lên, hoặc 6–8 nhân (Intel Core i5 thế hệ 10 / AMD Ryzen 5 3600 trở lên)",
      en: "Apple M1 or newer, or 6–8 cores (Intel Core i5 10th gen / AMD Ryzen 5 3600 or newer)",
      ja: "Apple M1 以降、または 6〜8 コア（Intel Core i5 第 10 世代 / AMD Ryzen 5 3600 以上）",
    },
    cpuShort: "Apple M1 or newer, or 6–8 core x86-64 CPU",
  },
} as const;

/** Values for schema.org SoftwareApplication (AC-016-26). */
export function schemaRequirements() {
  const min = requirements.minimum;
  return {
    operatingSystem: product.operatingSystems,
    memoryRequirements: `${min.ramGb} GB RAM minimum (${requirements.recommended.ramGb} GB recommended)`,
    storageRequirements: `${min.diskGb} GB free disk space minimum (${requirements.recommended.diskGb} GB recommended)`,
    processorRequirements: min.cpuShort,
  };
}

/** Models the app uses, by role (shown on /facts). */
export const modelFacts = {
  ocr: ["Apple Vision (macOS)", "Windows OCR (Windows)", ...ocrModels.map((m) => m.name)],
  translation: translationModels.map((m) => m.name),
};
