// Installer list for the Download page and the download buttons (AC-016-14, AC-016-21).

import data from "./downloads.json";
import type { Lang } from "../i18n/langs";

export type Os = "macos" | "windows" | "linux";
export type Arch = "aarch64" | "x86_64";

export interface Build {
  os: Os;
  arch: Arch;
  file: string;
  url: string;
  /** Bytes; null until the release script publishes the file. */
  size: number | null;
  sha256: string | null;
}

export const OS_LIST: Os[] = ["macos", "windows", "linux"];
export const OS_NAME: Record<Os, string> = { macos: "macOS", windows: "Windows", linux: "Linux" };

export const downloadsVersion: string = data.version;

/** Public repo that hosts the installers on GitHub Releases (dl.flashtrans.app does not exist). */
export const RELEASES_REPO = "https://github.com/nihs-labs/flash-trans-ai";
/** Releases page: target of every download link until that file is published. */
export const RELEASES_PAGE = `${RELEASES_REPO}/releases`;

/** A file counts as published once the release script has filled its size and SHA-256. */
export const published = (f: { size: number | null; sha256: string | null }) =>
  typeof f.size === "number" &&
  f.size > 0 &&
  typeof f.sha256 === "string" &&
  /^[0-9a-f]{64}$/i.test(f.sha256);

/** Link for one installer entry. */
export const installerUrl = (
  f: { file: string; size: number | null; sha256: string | null },
  version = data.version,
) => (published(f) ? `${RELEASES_REPO}/releases/download/v${version}/${f.file}` : RELEASES_PAGE);

export const builds: Build[] = data.files.map((f) => ({
  os: f.os as Os,
  arch: f.arch as Arch,
  file: f.file,
  url: installerUrl(f),
  size: f.size,
  sha256: f.sha256,
}));

/** Main installer for an OS (Apple Silicon for macOS unless Intel is known). */
export function primaryBuild(os: Os, arch?: Arch): Build {
  const list = builds.filter((b) => b.os === os);
  const exact = arch ? list.find((b) => b.arch === arch) : undefined;
  const preferred = exact ?? (os === "macos" ? list.find((b) => b.arch === "aarch64") : undefined) ?? list[0];
  if (!preferred) throw new Error(`no build for ${os}`);
  return preferred;
}

/** Architecture label shown next to the OS (AC-016-21). */
export function archLabel(b: Pick<Build, "os" | "arch" | "file">): string {
  if (b.os === "macos") return b.arch === "aarch64" ? "Apple Silicon" : "Intel";
  const kind = b.file.endsWith(".deb") ? " · .deb" : b.file.endsWith(".AppImage") ? " · AppImage" : "";
  return `x64${kind}`;
}

export function formatSize(bytes: number | null, lang: Lang): string | null {
  if (bytes == null) return null;
  const mb = bytes / 1_000_000;
  const s = mb >= 10 ? Math.round(mb).toString() : mb.toFixed(1);
  return `${lang === "vi" ? s.replace(".", ",") : s} MB`;
}
