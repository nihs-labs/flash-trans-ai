// Product facts as short self-contained sentences (AC-016-10), built from product.ts and
// the release data only — shared by /facts and llms.txt so they never disagree.
import { modelFacts, osVersions, product, requirements } from "../data/product";
import type { ReleaseNote } from "../data/releases";
import { fill, formatDate, ui } from "../i18n/ui";
import type { Lang } from "../i18n/langs";

export function factSentences(lang: Lang, release: ReleaseNote): string[] {
  const f = ui(lang).facts.items;
  const sep = lang === "ja" ? "、" : ", ";
  return [
    product.description[lang],
    `${product.name}: ${product.primaryUse[lang]}`,
    fill(f.os, {
      mac: osVersions.minimum.macos,
      win: osVersions.minimum.windows,
      linux: osVersions.minimum.linux,
    }),
    f.languages,
    Number(product.price.amount) === 0
      ? f.price
      : fill(f.pricePaid, { price: product.price.amount, currency: product.price.currency }),
    f.offline,
    f.network,
    fill(f.minimum, {
      cpu: requirements.minimum.cpu[lang],
      ram: requirements.minimum.ramGb,
      disk: requirements.minimum.diskGb,
    }),
    fill(f.recommended, { ram: requirements.recommended.ramGb, disk: requirements.recommended.diskGb }),
    fill(f.ocrModels, { list: modelFacts.ocr.join(sep) }),
    fill(f.translationModels, { list: modelFacts.translation.join(sep) }),
    fill(f.version, { version: release.version, date: formatDate(release.date, lang) }),
    fill(f.developer, { developer: product.developer }),
    fill(f.updated, { date: formatDate(product.updated, lang) }),
  ];
}
