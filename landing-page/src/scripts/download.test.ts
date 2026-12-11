// SPEC-016 AC-016-14, 21, 57, 78..83, 94: the download buttons in the browser. The HTML under test
// is the real component output (Astro Container API) built from fixture answers; the page runs in a
// happy-dom Window created per test (Astro components cannot be rendered inside the happy-dom
// vitest environment).
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { Window } from "happy-dom";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { resolveBuilds, type DownloadsData, type Resolved } from "../data/downloads";
import { fill, ui } from "../i18n/ui";
import { detectArch, detectOs } from "../lib/os";
import { renderButtons, renderDownloadPage } from "../test/render";
import { REPO, dNull, fakeFetcher } from "../test/release-fixtures";
import { checkRelease } from "../data/downloads";
import { enhanceDownloads } from "./download";

const UA = {
  mac: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
  win: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36",
  linux: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36",
  android:
    "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Mobile Safari/537.36",
  iphone: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148",
};
const t = ui("en");
const ROOT = fileURLToPath(new URL("../../", import.meta.url));

async function resolveWith(d: DownloadsData, fixtureName: string): Promise<Resolved> {
  const check = await checkRelease(
    fakeFetcher(fixtureName).fetcher,
    { LANDING_RELEASE_CHECK: "1" },
    { data: d, warn: () => {} },
  );
  return resolveBuilds(d, check, () => {});
}

let pages: { ok: string; none: string; partial: string };
let hero: { ok: string };
const d = dNull();
beforeAll(async () => {
  const ok = await resolveWith(d, "ok");
  const none = resolveBuilds(d, { kind: "unknown" }, () => {});
  const partial = await resolveWith(d, "partial");
  pages = {
    ok: await renderDownloadPage("en", d, ok),
    none: await renderDownloadPage("en", d, none),
    partial: await renderDownloadPage("en", d, partial),
  };
  hero = { ok: await renderButtons("en", "hero", ok) };
});

let win: Window;
const doc = () => win.document as unknown as Document;

/** Puts `html` in a fresh page at /download/<search>, runs the script. */
function open(html: string, ua: string, search = "", nav: object = {}) {
  win = new Window({
    url: `https://example.test/download/${search}`,
    settings: { disableJavaScriptEvaluation: true, disableCSSFileLoading: true },
  });
  win.document.body.innerHTML = html;
  enhanceDownloads(doc(), { userAgent: ua, ...nav } as Navigator);
  return {
    primary: doc().querySelector<HTMLAnchorElement>("[data-dl-primary]")!,
    select: (os: string) => doc().querySelector<HTMLElement>(`[data-dl-select="${os}"]`)!,
  };
}
const pressed = () =>
  [...doc().querySelectorAll("[data-dl-select]")]
    .filter((b) => b.getAttribute("aria-pressed") === "true")
    .map((b) => (b as HTMLElement).dataset.dlSelect);
const visibleIcon = (a: Element) =>
  [...a.querySelectorAll<SVGElement>("[data-os-icon]")]
    .filter((s) => s.style.display !== "none")
    .map((s) => s.dataset.osIcon);
const click = (el: Element) => {
  const e = new win.MouseEvent("click", { cancelable: true, bubbles: true });
  el.dispatchEvent(e as unknown as Event);
  return e;
};
const key = (el: Element, k: string) => {
  const e = new win.KeyboardEvent("keydown", { key: k, cancelable: true, bubbles: true });
  el.dispatchEvent(e as unknown as Event);
  return e;
};
const pinned = (file: string) => `${REPO}/releases/download/v0.1.0-rc.1/${file}`;
const WIN = "FlashTransAI_0.1.0-rc.1_x64-setup-unsigned.exe";

describe("visitor OS detection", () => {
  it("AC-016-14: detects macOS / Windows / Linux from the User-Agent; phones are not guessed", () => {
    expect(detectOs(UA.mac)).toBe("macos");
    expect(detectOs(UA.win)).toBe("windows");
    expect(detectOs(UA.linux)).toBe("linux");
    expect(detectOs(UA.android)).toBeNull();
    expect(detectOs(UA.iphone)).toBeNull();
    expect(detectOs("Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) Chrome/130.0")).toBeNull(); // ChromeOS: no build
    expect(detectOs("", "Windows")).toBe("windows");
    expect(detectArch("arm")).toBe("aarch64");
    expect(detectArch("x86")).toBe("x86_64");
    expect(detectArch(undefined)).toBeUndefined();
  });
});

describe("Download page: the main button follows the selected OS", () => {
  it("AC-016-14: on Windows the main button becomes the Windows build and all three selectors stay visible", () => {
    const { primary } = open(pages.ok, UA.win);
    expect(primary.getAttribute("href")).toBe(pinned(WIN));
    expect(primary.querySelector("[data-dl-label]")!.textContent).toBe("Download for Windows");
    expect(pressed()).toEqual(["windows"]);
    expect(doc().querySelectorAll("[data-dl-select]:not([hidden])")).toHaveLength(3);
  });

  it("AC-016-14: on Linux the main button is the AppImage; unknown devices keep the macOS build", () => {
    let { primary } = open(pages.ok, UA.linux);
    expect(primary.getAttribute("href")).toBe(pinned("FlashTransAI_0.1.0-rc.1_amd64.AppImage"));
    expect(pressed()).toEqual(["linux"]);
    ({ primary } = open(pages.ok, UA.android));
    expect(primary.getAttribute("href")).toBe(pinned("FlashTransAI_0.1.0-rc.1_aarch64-unsigned.dmg"));
    expect(pressed()).toEqual(["macos"]);
  });

  it("AC-016-21: the OS icon and architecture follow the selected OS", () => {
    const { primary } = open(pages.ok, UA.win);
    expect(visibleIcon(primary)).toEqual(["windows"]);
    expect(primary.querySelector("[data-dl-arch]")!.textContent).toBe("x64");
    const mac = open(pages.ok, UA.mac).primary;
    expect(visibleIcon(mac)).toEqual(["macos"]);
    expect(mac.querySelector("[data-dl-arch]")!.textContent).toBe("Apple Silicon");
  });

  it("AC-016-57: an OS that is not published shows 'coming soon' and the Releases page; a published one the file", () => {
    let { primary } = open(pages.none, UA.win);
    expect(primary.getAttribute("href")).toBe(`${REPO}/releases`);
    expect(primary.querySelector("[data-dl-label]")!.textContent).toBe(fill(t.dl.soonFor, { os: "Windows" }));
    ({ primary } = open(pages.ok, UA.win));
    expect(primary.getAttribute("href")).toBe(pinned(WIN));
    expect(primary.querySelector("[data-dl-label]")!.textContent).toBe(`${t.dl.for} Windows`);
  });

  it("AC-016-78: clicking an OS selector only switches the main button: no navigation, no download, ?os= in the URL", () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const { primary, select } = open(pages.partial, UA.mac);
    expect(pressed()).toEqual(["macos"]);
    const historyLength = win.history.length;
    for (const os of ["windows", "linux"] as const) {
      const e = click(select(os));
      expect(e.defaultPrevented, os).toBe(true);
      const target = JSON.parse(doc().querySelector<HTMLElement>("[data-dl]")!.dataset.targets!).find(
        (x: { os: string; primary: boolean }) => x.os === os && x.primary,
      );
      expect(primary.getAttribute("href")).toBe(target.url);
      expect(primary.querySelector("[data-dl-label]")!.textContent).toBe(target.label);
      expect(primary.querySelector("[data-dl-arch]")!.textContent).toBe(target.arch_label);
      expect(visibleIcon(primary)).toEqual([os]);
      expect(pressed()).toEqual([os]);
      expect(win.location.search).toBe(`?${new URLSearchParams({ os })}`);
      expect(win.location.hash).toBe("");
      expect(win.history.length).toBe(historyLength);
    }
    // partial: Windows and AppImage are published (pinned URL), macOS is not (Releases page)
    expect(primary.getAttribute("href")).toBe(pinned("FlashTransAI_0.1.0-rc.1_amd64.AppImage"));
    click(select("macos"));
    expect(primary.getAttribute("href")).toBe(`${REPO}/releases`);
    expect(fetchSpy).not.toHaveBeenCalled();
    fetchSpy.mockRestore();
  });

  it("AC-016-79: Enter and Space on an OS selector do the same; Space does not scroll the page", () => {
    for (const k of ["Enter", " "]) {
      const { primary, select } = open(pages.ok, UA.mac);
      const e = key(select("windows"), k);
      expect(e.defaultPrevented, JSON.stringify(k)).toBe(true);
      expect(primary.getAttribute("href")).toBe(pinned(WIN));
      expect(pressed()).toEqual(["windows"]);
      expect(win.location.search).toBe("?os=windows");
    }
    const { select } = open(pages.ok, UA.mac);
    expect(key(select("windows"), "a").defaultPrevented).toBe(false);
  });

  it("AC-016-80: ?os= wins over the User-Agent; a bad value is ignored; unknown devices keep macOS", () => {
    expect([open(pages.ok, UA.win, "?os=linux").primary.dataset.os, pressed()]).toEqual(["linux", ["linux"]]);
    expect([open(pages.ok, UA.win, "?os=foo").primary.dataset.os, pressed()]).toEqual([
      "windows",
      ["windows"],
    ]);
    expect([open(pages.ok, UA.win).primary.dataset.os, pressed()]).toEqual(["windows", ["windows"]]);
    expect([open(pages.ok, UA.android).primary.dataset.os, pressed()]).toEqual(["macos", ["macos"]]);
  });

  it("AC-016-81: macOS is always Apple Silicon (no architecture sniffing); Linux is the AppImage; the .deb is in the table", () => {
    const intelHint = {
      userAgentData: { platform: "macOS", getHighEntropyValues: async () => ({ architecture: "x86" }) },
    };
    let { primary } = open(pages.ok, UA.mac, "", intelHint);
    expect(primary.getAttribute("href")).toBe(pinned("FlashTransAI_0.1.0-rc.1_aarch64-unsigned.dmg"));
    expect(primary.querySelector("[data-dl-arch]")!.textContent).toBe("Apple Silicon");
    ({ primary } = open(pages.ok, UA.win, "?os=macos"));
    expect(primary.getAttribute("href")).toBe(pinned("FlashTransAI_0.1.0-rc.1_aarch64-unsigned.dmg"));
    open(pages.ok, UA.mac).select("linux").click();
    expect(doc().querySelector<HTMLAnchorElement>("[data-dl-primary]")!.getAttribute("href")).toBe(
      pinned("FlashTransAI_0.1.0-rc.1_amd64.AppImage"),
    );
    const tableLinks = [...doc().querySelectorAll("table[data-builds] a[data-file]")].map((a) =>
      a.getAttribute("href"),
    );
    expect(tableLinks).toHaveLength(4);
    expect(tableLinks).toContain(pinned("FlashTransAI_0.1.0-rc.1_amd64.deb"));
  });

  it("AC-016-94: with a published prerelease, Windows is a direct file link on the button and in the table", () => {
    const wrong = [/releases\/?$/, /releases\/tag\//, /releases\/latest/];
    for (const via of ["detect", "click"] as const) {
      const { primary, select } = open(pages.ok, via === "detect" ? UA.win : UA.mac);
      if (via === "click") click(select("windows"));
      expect(primary.getAttribute("href")).toBe(
        "https://github.com/nihs-labs/flash-trans-ai/releases/download/v0.1.0-rc.1/FlashTransAI_0.1.0-rc.1_x64-setup-unsigned.exe",
      );
      const row = doc().querySelector('table[data-builds] tr[data-os="windows"] a[data-file]')!;
      expect(row.getAttribute("href")).toBe(primary.getAttribute("href"));
      for (const re of wrong) expect(primary.getAttribute("href")).not.toMatch(re);
    }
  });
});

describe("Home page buttons lead to the Download page", () => {
  it("AC-016-82: the main button goes to the Download page with ?os=<visitor OS>; unknown devices keep the plain page", () => {
    let { primary } = open(hero.ok, UA.win);
    expect(primary.getAttribute("href")).toBe("/en/download/?os=windows");
    expect(primary.querySelector("[data-dl-label]")!.textContent).toBe("Download for Windows");
    expect(doc().querySelector<HTMLElement>('[data-dl-os="windows"]')!.hidden).toBe(true);
    expect(doc().querySelector<HTMLElement>('[data-dl-os="linux"]')!.hidden).toBe(false);
    ({ primary } = open(hero.ok, UA.android));
    expect(primary.getAttribute("href")).toBe("/en/download/");
    for (const os of ["macos", "windows", "linux"])
      expect(doc().querySelector(`[data-dl-os="${os}"]`)!.getAttribute("href")).toBe(
        `/en/download/?os=${os}`,
      );
  });
});

describe("AC-016-83: nothing is stored or sent", () => {
  it("AC-016-83: download.ts and os.ts have no storage, cookie, fetch or beacon", () => {
    for (const f of ["src/scripts/download.ts", "src/lib/os.ts"]) {
      const src = readFileSync(`${ROOT}${f}`, "utf8");
      for (const word of [
        "localStorage",
        "sessionStorage",
        "document.cookie",
        "indexedDB",
        "fetch(",
        "sendBeacon",
        "XMLHttpRequest",
      ])
        expect(src.includes(word), `${f}: ${word}`).toBe(false);
    }
  });
});
