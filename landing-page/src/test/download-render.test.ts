// SPEC-016 AC-016-54, 56, 85..87, 89, 90, 95, 96: the Download page parts rendered with the Astro
// Container API from fixture answers (no site build, no network).
import { Window } from "happy-dom";
import { describe, expect, it } from "vitest";
import {
  checkRelease,
  formatSize,
  resolveBuilds,
  type DownloadsData,
  type Resolved,
} from "../data/downloads";
import { LANGS, localePath, type Lang } from "../i18n/langs";
import { fill, formatDate, ui } from "../i18n/ui";
import { softwareApplication } from "../lib/jsonld";
import { renderDownloadPage } from "./render";
import { REPO, dMixed, dNull, dStable, fakeFetcher, fixture, releaseOf } from "./release-fixtures";

const window = new Window({ settings: { disableJavaScriptEvaluation: true, disableCSSFileLoading: true } });
const parse = (html: string) =>
  new window.DOMParser().parseFromString(html, "text/html") as unknown as Document;
const text = (e: Element | null | undefined) => (e?.textContent ?? "").replace(/\s+/g, " ").trim();

async function resolveWith(d: DownloadsData, f: string | object): Promise<Resolved> {
  const check = await checkRelease(
    fakeFetcher(f as string).fetcher,
    { LANDING_RELEASE_CHECK: "1" },
    { data: d, warn: () => {} },
  );
  return resolveBuilds(d, check, () => {});
}
const unknown = (d: DownloadsData) => resolveBuilds(d, { kind: "unknown" }, () => {});
const render = async (lang: Lang, d: DownloadsData, r: Resolved) =>
  parse(await renderDownloadPage(lang, d, r));
const targetsOf = (doc: Document) =>
  JSON.parse(doc.querySelector<HTMLElement>("[data-dl]")!.dataset.targets!) as {
    os: string;
    url: string;
    label: string;
    primary: boolean;
  }[];
const direct = (d: DownloadsData, file: string) => `${REPO}/releases/download/v${d.version}/${file}`;

describe("AC-016-54 / 55: links, sizes and hashes", () => {
  it("AC-016-54: published files link to the pinned asset with the API size and digest; the rest wait for release", async () => {
    const d = dNull();
    const r = await resolveWith(d, "partial");
    const ok = releaseOf("partial");
    for (const lang of LANGS) {
      const t = ui(lang);
      const doc = await render(lang, d, r);
      for (const row of doc.querySelectorAll("table[data-builds] tbody tr")) {
        const file = row.querySelector("[data-file]")!.textContent!.trim();
        const a = ok.assets.find((x) => x.name === file);
        if (a) {
          expect(row.querySelector("a[data-file]")!.getAttribute("href"), file).toBe(direct(d, file));
          expect(text(row.querySelector("[data-size]"))).toBe(formatSize(a.size, lang));
          expect(text(row.querySelector("[data-sha256]"))).toBe(a.digest!.replace("sha256:", ""));
          expect(
            targetsOf(doc).find((x) => x.url === direct(d, file)),
            file,
          ).toBeDefined();
        } else {
          expect(row.querySelector("a[data-file]")).toBeNull();
          expect(row.querySelector("a[data-soon]")!.getAttribute("href")).toBe(`${REPO}/releases`);
          expect(text(row.querySelector("a[data-soon]"))).toBe(t.dl.comingSoon);
          expect(text(row.querySelector("[data-size]"))).toBe(t.download.pending);
          expect(text(row.querySelector("[data-sha256]"))).toBe(t.download.pending);
        }
      }
    }
  });

  it("AC-016-55: with no release check, verified files link directly and the others say coming soon (every language)", async () => {
    const d = dMixed();
    const r = unknown(d);
    for (const lang of LANGS) {
      const t = ui(lang);
      const doc = await render(lang, d, r);
      const rows = [...doc.querySelectorAll("table[data-builds] tbody tr")];
      expect(rows).toHaveLength(4);
      for (const f of d.files) {
        const row = rows.find((x) => text(x.querySelector("[data-file]")) === f.file)!;
        const mine = targetsOf(doc).filter((x) => x.url === direct(d, f.file));
        if (f.size) {
          expect(row.querySelector("a[data-file]")!.getAttribute("href")).toBe(direct(d, f.file));
          expect(text(row.querySelector("[data-size]"))).toBe(formatSize(f.size, lang));
          expect(text(row.querySelector("[data-sha256]"))).toBe(f.sha256);
        } else {
          expect(row.querySelector("a[data-soon]")!.getAttribute("href")).toBe(`${REPO}/releases`);
          expect(text(row.querySelector("a[data-soon]"))).toBe(t.dl.comingSoon);
          expect(text(row.querySelector("[data-size]"))).toBe(t.download.pending);
          expect(text(row.querySelector("[data-sha256]"))).toBe(t.download.pending);
          expect(row.querySelector("a[data-file]")).toBeNull();
          expect(mine).toHaveLength(0);
          // its entry in data-targets is the Releases page
          const own = targetsOf(doc).filter((x) => x.os === f.os && x.url === `${REPO}/releases`);
          expect(own.length).toBeGreaterThan(0);
        }
      }
      // The main button of an OS that is not published: Releases page and "coming soon" label.
      const linux = targetsOf(doc).find((x) => x.os === "linux" && x.primary)!;
      expect([linux.url, linux.label]).toEqual([`${REPO}/releases`, fill(t.dl.soonFor, { os: "Linux" })]);
    }
  });
});

describe("AC-016-56: an OS with no file", () => {
  it("AC-016-56: Windows missing from downloads.json gives one 'coming soon' entry, no error, 3 OS selectors", async () => {
    const d = dNull();
    d.files = d.files.filter((f) => f.os !== "windows");
    const r = unknown(d);
    for (const lang of LANGS) {
      const t = ui(lang);
      const doc = await render(lang, d, r);
      expect(doc.querySelectorAll("[data-dl-select]")).toHaveLength(3);
      const wins = targetsOf(doc).filter((x) => x.os === "windows");
      expect(wins).toHaveLength(1);
      expect(wins[0]!.label).toBe(fill(t.dl.soonFor, { os: "Windows" }));
      const rows = doc.querySelectorAll('table[data-builds] tr[data-os="windows"]');
      expect(rows).toHaveLength(1);
      expect(text(rows[0]!.querySelector("[data-file]"))).toBe("—");
      expect(rows[0]!.querySelector("a[data-soon]")!.getAttribute("href")).toBe(`${REPO}/releases`);
      expect(text(rows[0]!.querySelector("a[data-soon]"))).toBe(t.dl.comingSoon);
    }
  });
});

describe("AC-016-85: preview label", () => {
  it("AC-016-85: shown for a -rc version and for a prerelease, hidden for a stable release", async () => {
    const stable = dStable();
    const stableBody = fixture("ok-stable") as { status: number; body: { prerelease: boolean } };
    const flagged = fixture("ok-stable") as { status: number; body: { prerelease: boolean } };
    flagged.body.prerelease = true;
    expect(stableBody.body.prerelease).toBe(false);
    const cases: [DownloadsData, Resolved, number][] = [
      [dNull(), unknown(dNull()), 1],
      [stable, await resolveWith(stable, "ok-stable"), 0],
      [stable, await resolveWith(stable, flagged), 1],
    ];
    for (const lang of LANGS)
      for (const [d, r, count] of cases) {
        const doc = await render(lang, d, r);
        const chips = [...doc.querySelectorAll("[data-preview]")].filter(
          (e) => text(e) === ui(lang).dl.preview,
        );
        expect(chips, `${lang} ${d.version}`).toHaveLength(count);
        expect(doc.querySelectorAll("[data-preview]")).toHaveLength(count);
      }
  });
});

describe("AC-016-86 / 87: notes for installers that are not signed", () => {
  const withNames = (rename: (f: string) => string): DownloadsData => {
    const d = dNull();
    for (const f of d.files) f.file = rename(f.file);
    return d;
  };
  const PATH = {
    vi: "Cài đặt hệ thống › Quyền riêng tư & Bảo mật › Vẫn mở",
    en: "System Settings › Privacy & Security › Open Anyway",
    ja: "システム設定 › プライバシーとセキュリティ › このまま開く",
  };
  const WIN = {
    vi: ["Thông tin thêm", "Vẫn chạy"],
    en: ["More info", "Run anyway"],
    ja: ["詳細情報", "実行"],
  };

  it("AC-016-86: an unsigned .dmg gets the Open Anyway path, the xattr command and the install guide link", async () => {
    const d = dNull();
    for (const lang of LANGS) {
      const doc = await render(lang, d, unknown(d));
      const notes = doc.querySelectorAll('[data-unsigned="macos"]');
      expect(notes).toHaveLength(1);
      expect(notes[0]!.closest('[data-os-block="macos"]')).not.toBeNull();
      expect(text(notes[0])).toContain(PATH[lang]);
      const code = notes[0]!.querySelectorAll("code");
      expect(code).toHaveLength(1);
      expect(text(code[0])).toBe("xattr -dr com.apple.quarantine /Applications/FlashTransAI.app");
      expect(notes[0]!.querySelector("a")!.getAttribute("href")).toBe(
        `${localePath(lang, "/help/install/")}#macos`,
      );
    }
    const signed = withNames((f) => f.replace("-unsigned", ""));
    expect(
      (await render("en", signed, unknown(signed))).querySelectorAll('[data-unsigned="macos"]'),
    ).toHaveLength(0);
  });

  it("AC-016-87: an unsigned .exe gets the SmartScreen steps and the install guide link", async () => {
    const d = dNull();
    for (const lang of LANGS) {
      const doc = await render(lang, d, unknown(d));
      const notes = doc.querySelectorAll('[data-unsigned="windows"]');
      expect(notes).toHaveLength(1);
      for (const w of WIN[lang]) expect(text(notes[0])).toContain(w);
      expect(notes[0]!.querySelector("a")!.getAttribute("href")).toBe(
        `${localePath(lang, "/help/install/")}#windows`,
      );
    }
    const signed = withNames((f) => f.replace("-unsigned", ""));
    expect(
      (await render("en", signed, unknown(signed))).querySelectorAll('[data-unsigned="windows"]'),
    ).toHaveLength(0);
  });
});

describe("AC-016-89 / 90: version shown comes from downloads.json", () => {
  it("AC-016-89: the version line has the version and date of downloads.json, not the release notes", async () => {
    for (const lang of LANGS) {
      const t = ui(lang);
      const dated = dNull();
      const doc = await render(lang, dated, unknown(dated));
      const line = text(doc.querySelector("[data-version-line]"));
      expect(line).toContain(
        fill(t.download.latest, { version: "0.1.0-rc.1", date: formatDate("2026-12-10", lang) }),
      );
      expect(line).not.toMatch(/(?<![\d.])0\.1\.0(?![\d.-])/); // the release notes snapshot is 0.1.0
      const undated = { ...dNull(), releasedAt: null };
      const doc2 = await render(lang, undated, unknown(undated));
      expect(text(doc2.querySelector("[data-version-line]"))).toContain(
        fill(t.download.version, { version: "0.1.0-rc.1" }),
      );
    }
  });

  it("AC-016-90: SoftwareApplication carries softwareVersion from downloads.json and datePublished only when known", () => {
    for (const lang of LANGS) {
      const a = softwareApplication(lang, { version: "0.1.0-rc.1", date: "2026-12-10" });
      expect([a.softwareVersion, a.datePublished]).toEqual(["0.1.0-rc.1", "2026-12-10"]);
      const b = softwareApplication(lang, { version: "0.1.0-rc.1", date: null });
      expect(b.softwareVersion).toBe("0.1.0-rc.1");
      expect(b).not.toHaveProperty("datePublished");
    }
  });
});

describe("AC-016-95 / 96: direct links, all-releases link, SHA256SUMS", () => {
  it("AC-016-95: every published file is a direct link everywhere; the Releases page is only the side link and 'coming soon'", async () => {
    for (const name of ["ok", "partial"]) {
      const d = dNull();
      const r = await resolveWith(d, name);
      for (const lang of LANGS) {
        const doc = await render(lang, d, r);
        const targets = targetsOf(doc);
        for (const b of r.builds.filter((x) => x.published)) {
          expect(
            targets.filter((x) => x.url === direct(d, b.file)).length,
            `${name} ${b.file} data-targets`,
          ).toBe(1);
          const row = [...doc.querySelectorAll("table[data-builds] tbody tr")].find(
            (x) => text(x.querySelector("[data-file]")) === b.file,
          )!;
          expect(row.querySelector("a[data-file]")!.getAttribute("href")).toBe(direct(d, b.file));
          for (const a of row.querySelectorAll("a[href]")) {
            expect(a.getAttribute("href")).not.toBe(`${REPO}/releases`);
            expect(a.getAttribute("href")).not.toContain("/releases/tag/");
          }
        }
        const primaryHrefs = [...doc.querySelectorAll("[data-dl] a[href]")].map((a) =>
          a.getAttribute("href")!,
        );
        expect(primaryHrefs.some((h) => h.includes("/releases/tag/"))).toBe(false);
        const all = doc.querySelectorAll("a[data-all-releases]");
        expect(all).toHaveLength(1);
        expect(all[0]!.getAttribute("href")).toBe(`${REPO}/releases`);
        expect(text(all[0])).toBe(ui(lang).dl.allReleases);
        expect(all[0]!.closest("[data-dl]")).toBeNull();
        expect(all[0]!.closest("table")).toBeNull();
      }
    }
  });

  it("AC-016-96: the SHA256SUMS link exists only when the release has that file", async () => {
    const d = dNull();
    for (const lang of LANGS) {
      const withSums = await render(lang, d, await resolveWith(d, "ok"));
      const links = withSums.querySelectorAll("a[data-sums]");
      expect(links).toHaveLength(1);
      expect(links[0]!.getAttribute("href")).toBe(`${REPO}/releases/download/v0.1.0-rc.1/SHA256SUMS`);
      expect(text(links[0])).toBe(ui(lang).dl.sums);
      expect(
        (await render(lang, d, await resolveWith(d, "partial"))).querySelectorAll("a[data-sums]"),
      ).toHaveLength(0);
      expect((await render(lang, d, unknown(d))).querySelectorAll("a[data-sums]")).toHaveLength(0);
    }
  });
});
