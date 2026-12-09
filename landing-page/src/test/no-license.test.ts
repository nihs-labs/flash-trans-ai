// Free GPL build: no license / Pro / Business wording on the built site (dist/), in vi / en / ja.
// Also the install guide for unsigned builds. AC ids refer to the project specs.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import catalog from "../data/model-catalog.json";
import { LANGS, localePath, type Lang } from "../i18n/langs";
import { PAGE_PATHS } from "../i18n/ui";
import { ROOT, distFiles, htmlPages, page, readDist } from "./dist";

// Allowed full strings (not single words): hardware name, rewritten-copy style name, and a font name
// credited on the data-sources page.
const ALLOWED = ["MacBook Pro", "Business email", "Be Vietnam Pro"];
const FORBIDDEN: RegExp[] = [
  /\bpro\b/i,
  /\bbusiness\b/i,
  /license key/i,
  /kích hoạt license/i,
  /kích hoạt bản quyền/i,
  /khoá bản quyền/i,
  /ライセンスキー/,
  /ライセンスを有効化/,
];

/** Visible text + alt + title + meta description of an HTML page, and JSON-LD text. */
function visibleText(html: string): string {
  const parts: string[] = [];
  const body = html
    .replace(/<style[\s\S]*?<\/style>/g, " ")
    .replace(/<script(?![^>]*ld\+json)[\s\S]*?<\/script>/g, " ");
  for (const m of body.matchAll(/<script[^>]*ld\+json[^>]*>([\s\S]*?)<\/script>/g)) parts.push(m[1]);
  for (const m of body.matchAll(/\b(?:alt|title|content)="([^"]*)"/g)) parts.push(m[1]);
  parts.push(body.replace(/<script[\s\S]*?<\/script>/g, " ").replace(/<[^>]+>/g, " "));
  return parts.join(" \n ").replace(/&amp;/g, "&").replace(/&#39;/g, "'");
}
function offenders(text: string): string[] {
  let t = text;
  for (const a of ALLOWED) t = t.split(a).join(" ");
  return FORBIDDEN.filter((re) => re.test(t)).map(String);
}

const mainText = (d: Document) => d.querySelector("main")!.textContent!.replace(/\s+/g, " ");

describe("free build wording (dist)", () => {
  it("AC-055-31: no Pro / Business / license-key wording on any page or llms*.txt", () => {
    const bad: string[] = [];
    for (const p of htmlPages()) {
      const o = offenders(visibleText(readDist(`${p.replace(/^\//, "")}index.html`)));
      if (o.length) bad.push(`${p}: ${o.join(", ")}`);
    }
    for (const f of distFiles().filter((f) => /^llms.*\.txt$/.test(f))) {
      const o = offenders(readFileSync(`${ROOT}dist/${f}`, "utf8"));
      if (o.length) bad.push(`${f}: ${o.join(", ")}`);
    }
    expect(htmlPages().length).toBeGreaterThan(20);
    expect(bad).toEqual([]);
  });

  it("AC-055-32: the model table has no Pro / Free column and one row per catalog model", () => {
    const ui = readFileSync(`${ROOT}src/i18n/ui.ts`, "utf8");
    expect(ui).not.toMatch(/^\s+pro: "Pro",/m);
    expect(ui).not.toMatch(/^\s+free: "/m);
    expect(readFileSync(`${ROOT}src/components/ModelTable.astro`, "utf8")).not.toMatch(
      /t\.(pro|free|plan)\b/,
    );
    const models = (catalog as { models: { id: string; kind: string }[] }).models.filter(
      (m) => m.kind === "translate",
    );
    for (const lang of LANGS) {
      const d = page(localePath(lang, "/help/choose-model/"));
      const heads = [...d.querySelectorAll("table[data-models] thead th")];
      expect(heads.length, lang).toBe(4);
      expect(d.querySelectorAll("table[data-models] tbody tr").length, lang).toBe(models.length);
    }
  });

  it("AC-055-33: privacy page and FAQ 06-privacy no longer list license activation", () => {
    const rx = /license|giấy phép|ライセンス|device_hash/i;
    for (const lang of LANGS) {
      const privacy = page(localePath(lang, PAGE_PATHS.privacy));
      expect(mainText(privacy), lang).not.toMatch(rx);
      const help = page(localePath(lang, "/help/privacy/"));
      expect(mainText(help), lang).not.toMatch(rx);
      const faq = page(localePath(lang, PAGE_PATHS.faq)).getElementById("06-privacy")!;
      expect(faq.textContent, lang).not.toMatch(rx);
    }
  });
});

const install = (lang: Lang) => page(localePath(lang, "/help/install/"));
const section = (d: Document, id: string): Element[] => {
  const out: Element[] = [];
  for (
    let el = d.getElementById(id)?.nextElementSibling ?? null;
    el && el.tagName !== "H2";
    el = el.nextElementSibling
  )
    out.push(el);
  return out;
};
const textOf = (d: Document, id: string) =>
  section(d, id)
    .map((e) => e.textContent)
    .join(" ")
    .replace(/\s+/g, " ");
const codes = (d: Document, id: string) =>
  section(d, id).flatMap((e) => [...e.querySelectorAll("code")].map((c) => c.textContent ?? ""));

describe("install guide (dist)", () => {
  it("AC-056-53: macos / windows / linux sections each have a numbered step", () => {
    for (const lang of LANGS)
      for (const id of ["macos", "windows", "linux"])
        expect(
          section(install(lang), id).some((e) => e.tagName === "OL"),
          `${lang} ${id}`,
        ).toBe(true);
  });

  it("AC-056-54: macOS Open Anyway path, chip variants and the xattr fallback", () => {
    const path = {
      vi: "Cài đặt hệ thống › Quyền riêng tư & Bảo mật › Vẫn mở",
      en: "System Settings › Privacy & Security › Open Anyway",
      ja: "システム設定 › プライバシーとセキュリティ › このまま開く",
    };
    const note = {
      vi: "tải từ Internet” của đúng app này",
      en: "downloaded from the Internet” flag from this one app",
      ja: "このアプリだけから「インターネットからダウンロード」のフラグを外します",
    };
    for (const lang of LANGS) {
      const d = install(lang);
      const t = textOf(d, "macos");
      expect(t, lang).toContain(path[lang]);
      expect(t, lang).toContain("_aarch64.dmg");
      expect(t, lang).toContain("_x64.dmg");
      expect(codes(d, "macos"), lang).toContain(
        "xattr -dr com.apple.quarantine /Applications/FlashTransAI.app",
      );
      expect(t, lang).toContain(note[lang]);
    }
  });

  it("AC-056-55: Windows SmartScreen steps and the unsigned notice", () => {
    const want = {
      vi: ["Thông tin thêm", "Vẫn chạy", "chưa ký số"],
      en: ["More info", "Run anyway", "not code-signed"],
      ja: ["詳細情報", "実行", "コード署名されていません"],
    };
    for (const lang of LANGS) {
      const t = textOf(install(lang), "windows");
      for (const w of want[lang]) expect(t, `${lang} ${w}`).toContain(w);
      expect(t, lang).toContain("x64-setup.exe");
    }
  });

  it("AC-056-56: Linux commands in code blocks and the .deb does not self-update", () => {
    const note = { vi: "không tự cập nhật", en: "does not update itself", ja: "自動更新されません" };
    for (const lang of LANGS) {
      const d = install(lang);
      expect(codes(d, "linux"), lang).toContain("chmod +x FlashTransAI_*.AppImage");
      expect(codes(d, "linux"), lang).toContain("sudo apt install ./FlashTransAI_*_amd64.deb");
      expect(textOf(d, "linux"), lang).toContain(note[lang]);
    }
  });

  it("AC-056-57: SHA-256 commands and a link to the release SHA256SUMS", () => {
    for (const lang of LANGS) {
      const d = install(lang);
      const c = codes(d, "verify-sha256").join("\n");
      expect(c, lang).toContain("shasum -a 256");
      expect(c, lang).toContain("Get-FileHash -Algorithm SHA256");
      expect(c, lang).toContain("sha256sum");
      expect(textOf(d, "verify-sha256"), lang).toContain("SHA256SUMS");
      const links = section(d, "verify-sha256").flatMap((e) => [...e.querySelectorAll("a")]);
      expect(
        links.map((a) => a.getAttribute("href")),
        lang,
      ).toContain("https://github.com/nihs-labs/flash-trans-ai/releases");
    }
  });

  it("AC-056-68: Screen Recording re-grant note with both macOS 14 and 15 paths", () => {
    const want = {
      vi: ["Ghi màn hình & âm thanh hệ thống", "Quyền riêng tư & Bảo mật › Ghi màn hình."],
      en: ["Screen & System Audio Recording", "Privacy & Security › Screen Recording."],
      ja: ["画面収録とシステムオーディオ録音", "プライバシーとセキュリティ › 画面収録。"],
    };
    for (const lang of LANGS) {
      const n = install(lang).querySelector('[data-note="tcc-reset"]');
      expect(n, lang).not.toBeNull();
      for (const w of want[lang]) expect(n!.textContent, lang).toContain(w);
    }
  });
});
