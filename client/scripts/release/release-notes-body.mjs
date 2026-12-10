// SPEC-056 AC-056-31, 48: than GitHub Release = noi dung muc ghi chu + huong dan kiem tep.
import { channelOf } from "./common.mjs";
import { releaseBody } from "./make-release-notes.mjs";

/**
 * Pure. `notes` = ghi chu cua ban (client/releases/<v>.json) hoac null; `unsigned` = { macos, windows } (chua ky OS);
 * `updater` = goi cap nhat co chu ky; `files` = [{name, size}].
 */
export function renderReleaseBody({ version, notes, unsigned = {}, updater = true, files = [] }) {
  const out = [];
  if (notes) out.push(releaseBody(version, notes).trimEnd(), "");
  else
    out.push(
      `## FlashTransAI ${version}${channelOf(version) === "stable" ? "" : ` (${channelOf(version)})`}`,
      "",
    );
  const warn = [];
  if (unsigned.macos !== false)
    warn.push(
      "macOS: not notarized (ad-hoc signed). Open it with System Settings > Privacy & Security > Open Anyway.",
    );
  if (unsigned.windows !== false)
    warn.push("Windows: not code-signed yet. SmartScreen: More info > Run anyway.");
  if (!updater)
    warn.push("This build has no in-app updater signature: download new versions from the Releases page.");
  if (warn.length) out.push("### Notes", "", ...warn.map((w) => `- ${w}`), "");
  out.push(
    "### Verify your download",
    "",
    "`SHA256SUMS` lists the SHA-256 of every file: `shasum -a 256 <file>` (macOS), `sha256sum <file>` (Linux), `Get-FileHash -Algorithm SHA256 <file>` (Windows).",
    "",
  );
  if (files.length) out.push("### Files", "", ...files.map((f) => `- \`${f.name}\` (${f.size} bytes)`), "");
  return out.join("\n") + "\n";
}
