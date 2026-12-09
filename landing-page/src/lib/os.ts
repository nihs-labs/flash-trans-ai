// Visitor OS detection for the download buttons (AC-016-14). Runs in the browser only;
// the static HTML always lists every installer so it works without JavaScript.

import type { Arch, Os } from "../data/downloads";

/** OS from the User-Agent (and the UA-CH platform when available). Phones/tablets → null. */
export function detectOs(ua: string, platform = ""): Os | null {
  const s = `${platform} ${ua}`;
  if (/Android|iPhone|iPad|iPod|Mobile|CrOS/i.test(s)) return null;
  if (/Windows|Win64|Win32/i.test(s)) return "windows";
  if (/Mac ?OS|Macintosh|macOS/i.test(s)) return "macos";
  if (/Linux|X11|Ubuntu|Fedora/i.test(s)) return "linux";
  return null;
}

/** CPU architecture from UA-CH `architecture` ("arm" / "x86"); unknown → undefined. */
export function detectArch(architecture?: string): Arch | undefined {
  if (!architecture) return undefined;
  if (/arm/i.test(architecture)) return "aarch64";
  if (/x86/i.test(architecture)) return "x86_64";
  return undefined;
}
