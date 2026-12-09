// Third-party sources shown on "Data sources & licenses" (SPEC-016 AC-016-18).
// Must match docs/legal/third-party-data-licenses.md and the app model catalog.

import type { Localized } from "./product";
import { translationModels, ocrModels } from "./product";

export interface Source {
  name: string;
  use: Localized;
  license: string;
  author: string;
  url: string;
}

export const dictionarySources: Source[] = [
  {
    name: "JMdict",
    use: {
      vi: "Từ vựng, cách đọc, từ loại, nghĩa tiếng Anh",
      en: "Vocabulary, readings, parts of speech, English glosses",
      ja: "語彙、読み、品詞、英語の訳語",
    },
    license: "CC BY-SA 4.0",
    author: "Electronic Dictionary Research and Development Group (EDRDG)",
    url: "https://www.edrdg.org/wiki/index.php/JMdict-EDICT_Dictionary_Project",
  },
  {
    name: "KANJIDIC2",
    use: {
      vi: "Kanji: âm On/Kun, số nét, bộ thủ, cấp JLPT",
      en: "Kanji: On/Kun readings, stroke count, radicals, JLPT level",
      ja: "漢字：音読み・訓読み、画数、部首、JLPT レベル",
    },
    license: "CC BY-SA 4.0",
    author: "Electronic Dictionary Research and Development Group (EDRDG)",
    url: "https://www.edrdg.org/wiki/index.php/KANJIDIC_Project",
  },
  {
    name: "KanjiVG",
    use: { vi: "Thứ tự nét viết", en: "Stroke order", ja: "筆順" },
    license: "CC BY-SA 3.0",
    author: "© Ulrich Apel",
    url: "https://kanjivg.tagaini.net/",
  },
  {
    name: "Unicode Unihan (kVietnamese)",
    use: { vi: "Âm Hán Việt", en: "Sino-Vietnamese readings", ja: "漢越音" },
    license: "Unicode License v3",
    author: "© Unicode, Inc.",
    url: "https://www.unicode.org/license.txt",
  },
  {
    name: "Tatoeba",
    use: { vi: "Câu ví dụ (chỉ văn bản)", en: "Example sentences (text only)", ja: "例文（テキストのみ）" },
    license: "CC BY 2.0 FR",
    author: "Tatoeba contributors",
    url: "https://tatoeba.org/",
  },
  {
    name: "Wiktionary (Kaikki / wiktextract)",
    use: {
      vi: "Nghĩa tiếng Việt bổ sung",
      en: "Additional Vietnamese meanings",
      ja: "ベトナム語の補足の意味",
    },
    license: "CC BY-SA 4.0, GFDL",
    author: "Wiktionary contributors",
    url: "https://en.wiktionary.org/wiki/Wiktionary:Copyrights",
  },
  {
    name: "UniDic",
    use: {
      vi: "Từ điển tách từ, cách đọc",
      en: "Word segmentation and readings dictionary",
      ja: "形態素解析・読みの辞書",
    },
    license: "BSD",
    author: "© The UniDic Consortium (NINJAL)",
    url: "https://clrd.ninjal.ac.jp/unidic/",
  },
  {
    name: "Lindera",
    use: { vi: "Tách từ tiếng Nhật", en: "Japanese word segmentation", ja: "日本語の形態素解析" },
    license: "MIT",
    author: "Lindera contributors",
    url: "https://github.com/lindera/lindera",
  },
];

const MODEL_LINKS: Record<string, { author: string; url: string }> = {
  "paddleocr-ja-en": {
    author: "PaddlePaddle (ONNX: monkt)",
    url: "https://huggingface.co/monkt/paddleocr-onnx",
  },
  "paddleocr-en": {
    author: "PaddlePaddle (ONNX: monkt)",
    url: "https://huggingface.co/monkt/paddleocr-onnx",
  },
  "qwen3-1.7b-q4km": { author: "Qwen team, Alibaba Cloud", url: "https://huggingface.co/Qwen" },
  "qwen3-4b-2507-q4km": { author: "Qwen team, Alibaba Cloud", url: "https://huggingface.co/Qwen" },
  "translategemma-4b-q4km": { author: "Google", url: "https://ai.google.dev/gemma/terms" },
};

export const modelSources: Source[] = [...ocrModels, ...translationModels].map((m) => ({
  name: m.name,
  use:
    m.kind === "ocr"
      ? { vi: "Đọc chữ (OCR)", en: "Text recognition (OCR)", ja: "文字認識（OCR）" }
      : { vi: "Dịch", en: "Translation", ja: "翻訳" },
  license: m.license,
  author: MODEL_LINKS[m.id]?.author ?? "—",
  url: MODEL_LINKS[m.id]?.url ?? "https://huggingface.co/",
}));

export const softwareSources: Source[] = [
  {
    name: "llama.cpp",
    use: {
      vi: "Chạy model dịch trên CPU",
      en: "Runs translation models on the CPU",
      ja: "CPU で翻訳モデルを実行",
    },
    license: "MIT",
    author: "ggml authors",
    url: "https://github.com/ggml-org/llama.cpp",
  },
  {
    name: "ONNX Runtime",
    use: { vi: "Chạy model OCR PaddleOCR", en: "Runs the PaddleOCR models", ja: "PaddleOCR モデルの実行" },
    license: "MIT",
    author: "Microsoft",
    url: "https://github.com/microsoft/onnxruntime",
  },
  {
    name: "Be Vietnam Pro, Playfair Display",
    use: { vi: "Phông chữ", en: "Fonts", ja: "フォント" },
    license: "SIL Open Font License 1.1",
    author: "Be Vietnam Pro: Lâm Bảo, Tony Le, ViệtAnh Nguyễn; Playfair: Claus Eggers Sørensen",
    url: "https://fonts.google.com/",
  },
];
