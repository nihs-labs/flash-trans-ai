// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { detectArch, detectOs } from "../lib/os";
import { enhanceDownloads } from "./download";

const UA = {
  mac: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
  win: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36",
  linux: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36",
  android:
    "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Mobile Safari/537.36",
  iphone: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148",
};

const targets = [
  {
    os: "macos",
    arch: "aarch64",
    url: "/m-arm.dmg",
    label: "Download for macOS",
    arch_label: "Apple Silicon",
  },
  { os: "macos", arch: "x86_64", url: "/m-x64.dmg", label: "Download for macOS", arch_label: "Intel" },
  { os: "windows", arch: "x86_64", url: "/w.exe", label: "Download for Windows", arch_label: "x64" },
  {
    os: "linux",
    arch: "x86_64",
    url: "/l.AppImage",
    label: "Download for Linux",
    arch_label: "x64 · AppImage",
  },
];

function mount(page?: string) {
  document.body.innerHTML = `
    <div data-dl data-targets='${JSON.stringify(targets)}'>
      <a data-dl-primary href="/m-arm.dmg" ${page ? `data-page="${page}"` : ""}>
        <svg data-os-icon="macos"></svg><svg data-os-icon="windows"></svg><svg data-os-icon="linux"></svg>
        <span data-dl-label>Download for macOS</span><small data-dl-arch>Apple Silicon</small>
      </a>
      <a data-dl-os="macos" hidden href="/m-arm.dmg">macOS</a>
      <a data-dl-os="windows" href="/w.exe">Windows</a>
      <a data-dl-os="linux" href="/l.AppImage">Linux</a>
    </div>`;
  return document.querySelector<HTMLAnchorElement>("[data-dl-primary]")!;
}
const visibleIcon = (a: Element) =>
  [...a.querySelectorAll<SVGElement>("[data-os-icon]")]
    .filter((s) => s.style.display !== "none")
    .map((s) => s.dataset.osIcon);
const hiddenOs = () =>
  [...document.querySelectorAll<HTMLElement>("[data-dl-os]")]
    .filter((a) => a.hidden)
    .map((a) => a.dataset.dlOs);

describe("download buttons follow the visitor's OS", () => {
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

  it("AC-016-14: on Windows the primary button becomes the Windows build and the others stay linked", async () => {
    const primary = mount();
    await enhanceDownloads(document, { userAgent: UA.win });
    expect(primary.getAttribute("href")).toBe("/w.exe");
    expect(primary.querySelector("[data-dl-label]")!.textContent).toBe("Download for Windows");
    expect(hiddenOs()).toEqual(["windows"]);
  });

  it("AC-016-14: on Linux the primary is the Linux build; unknown devices keep all links", async () => {
    let primary = mount();
    await enhanceDownloads(document, { userAgent: UA.linux });
    expect(primary.getAttribute("href")).toBe("/l.AppImage");
    expect(hiddenOs()).toEqual(["linux"]);
    primary = mount();
    await enhanceDownloads(document, { userAgent: UA.android });
    expect(primary.getAttribute("href")).toBe("/m-arm.dmg");
    expect(hiddenOs()).toEqual(["macos"]);
  });

  it("AC-016-21: the OS icon and architecture follow the visitor (Apple Silicon / Intel)", async () => {
    let primary = mount();
    await enhanceDownloads(document, { userAgent: UA.win });
    expect(visibleIcon(primary)).toEqual(["windows"]);
    expect(primary.querySelector("[data-dl-arch]")!.textContent).toBe("x64");

    primary = mount();
    const intelMac = {
      userAgent: UA.mac,
      userAgentData: { platform: "macOS", getHighEntropyValues: async () => ({ architecture: "x86" }) },
    };
    await enhanceDownloads(document, intelMac as unknown as Navigator);
    expect(primary.getAttribute("href")).toBe("/m-x64.dmg");
    expect(primary.querySelector("[data-dl-arch]")!.textContent).toBe("Intel");
    expect(visibleIcon(primary)).toEqual(["macos"]);
  });

  it("AC-016-14: hero buttons keep pointing to the Download page", async () => {
    const primary = mount("/download/");
    await enhanceDownloads(document, { userAgent: UA.linux });
    expect(primary.getAttribute("href")).toBe("/download/");
    expect(primary.querySelector("[data-dl-label]")!.textContent).toBe("Download for Linux");
  });
});
