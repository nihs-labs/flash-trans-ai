// `pnpm downloads:update v<version>`: rewrites src/data/downloads.json from a GitHub release
// (SPEC-016 AC-016-59, 91, 92, 97). The release comes from the GitHub REST API, or from a saved
// response with `--from <file>`. Input that does not look like an app release is refused with
// exit code 1 and the data file is left untouched, byte for byte.
//
//   node scripts/update-downloads.mjs <tag> [--from <file.json>] [--data <downloads.json>] [--force] [--allow-prerelease]
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";

const DEFAULT_DATA = fileURLToPath(new URL("../src/data/downloads.json", import.meta.url));
const TAG_RE = /^v(\d+\.\d+\.\d+(?:-rc\.\d+)?)$/;
const COMMENT =
  "Installers of the release shown on the Download page. Written by `pnpm downloads:update v<version>`; whether a file is published is re-checked against the GitHub release at build time.";
const IGNORED = [
  /^SHA256SUMS$/,
  /\.sig$/,
  /\.app\.tar\.gz$/,
  /\.msi$/,
  /\.msix$/,
  /^latest\.json$/,
  /^releases\.json$/,
];

class UpdateError extends Error {}

const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Semver order for `x.y.z` and `x.y.z-rc.n`; a version without suffix is newer than any `-rc` of the same number. */
export function compareVersions(a, b) {
  const parse = (v) => {
    const m = /^(\d+)\.(\d+)\.(\d+)(?:-rc\.(\d+))?$/.exec(v);
    if (!m) throw new UpdateError(`not a version: ${v}`);
    return [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? Infinity : Number(m[4])];
  };
  const [x, y] = [parse(a), parse(b)];
  for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1;
  return 0;
}

/** The slots of an app release, in the order of `files`. */
const slots = (V) => [
  {
    id: "macOS Apple Silicon .dmg",
    os: "macos",
    arch: "aarch64",
    re: new RegExp(`^FlashTransAI_${V}_aarch64(-unsigned)?\\.dmg$`),
    required: true,
  },
  {
    id: "Windows -setup .exe",
    os: "windows",
    arch: "x86_64",
    re: new RegExp(`^FlashTransAI_${V}_x64-setup(-unsigned)?\\.exe$`),
    required: true,
  },
  {
    id: "Linux .AppImage",
    os: "linux",
    arch: "x86_64",
    re: new RegExp(`^FlashTransAI_${V}_amd64\\.AppImage$`),
    required: true,
  },
  {
    id: "Linux .deb",
    os: "linux",
    arch: "x86_64",
    re: new RegExp(`^FlashTransAI_${V}_amd64\\.deb$`),
    required: false,
  },
];

/**
 * Pure: the new downloads data for `release`, or throws UpdateError.
 * @param {{tag_name: string, draft: boolean, published_at?: string, assets: {name: string, state: string, size: number, digest?: string}[]}} release
 * @param {{repo: string, version?: string}} prevD
 * @param {{warn?: (msg: string) => void}} [opts]
 */
export function downloadsFromRelease(release, prevD, opts = {}) {
  const warn = opts.warn ?? ((m) => console.warn(m));
  if (!release || typeof release !== "object") throw new UpdateError("release response is not an object");
  if (release.draft === true) throw new UpdateError(`release ${release.tag_name} is a draft`);
  const tag = TAG_RE.exec(String(release.tag_name));
  if (!tag)
    throw new UpdateError(
      `tag "${release.tag_name}" is not an app release (expected v<x.y.z> or v<x.y.z>-rc.<n>)`,
    );
  const version = tag[1];
  const V = escapeRe(version);
  const list = slots(V);
  const intel = new RegExp(`^FlashTransAI_${V}_x64(-unsigned)?\\.dmg$`);
  const assets = Array.isArray(release.assets) ? release.assets : [];
  const found = list.map(() => []);
  for (const a of assets) {
    const i = list.findIndex((s) => s.re.test(a.name));
    if (i >= 0) {
      if (a.state !== "uploaded") throw new UpdateError(`asset ${a.name} is not uploaded (state ${a.state})`);
      if (!Number.isInteger(a.size) || a.size <= 0) throw new UpdateError(`asset ${a.name} has no size`);
      found[i].push(a);
    } else if (intel.test(a.name)) {
      warn(`skipped ${a.name}: no macOS Intel build is offered`);
    } else if (!IGNORED.some((re) => re.test(a.name))) {
      warn(`skipped ${a.name}: not an installer of this release`);
    }
  }
  const files = [];
  list.forEach((s, i) => {
    if (found[i].length > 1)
      throw new UpdateError(`two assets for ${s.id}: ${found[i].map((a) => a.name).join(", ")}`);
    if (found[i].length === 0) {
      if (s.required) throw new UpdateError(`release has no ${s.id}`);
      return;
    }
    const a = found[i][0];
    const m = /^sha256:([0-9a-f]{64})$/.exec(a.digest ?? "");
    if (!m) warn(`${a.name} has no SHA-256 digest in the API response`);
    files.push({ os: s.os, arch: s.arch, file: a.name, size: a.size, sha256: m ? m[1] : null });
  });
  const day = /^(\d{4}-\d{2}-\d{2})/.exec(release.published_at ?? "");
  return { $comment: COMMENT, version, releasedAt: day ? day[1] : null, repo: prevD.repo, files };
}

/** Throws when moving from prevD.version to `version` should not happen without a flag. */
function checkVersionMove(prevVersion, version, flags) {
  if (!prevVersion) return;
  if (!flags.force && compareVersions(version, prevVersion) < 0)
    throw new UpdateError(`version goes backwards: ${version} is older than ${prevVersion} (use --force)`);
  if (!flags.allowPrerelease && !prevVersion.includes("-rc.") && version.includes("-rc."))
    throw new UpdateError(
      `stable version ${prevVersion} is shown; will not switch to prerelease ${version} (use --allow-prerelease)`,
    );
}

const serialize = (d) => `${JSON.stringify(d, null, 2)}\n`;

/**
 * CLI body. Returns the exit code; never touches the data file unless everything checked out.
 * @param {string[]} argv
 * @param {{fetcher?: typeof fetch, env?: Record<string, string | undefined>, stdout?: (s: string) => void, stderr?: (s: string) => void}} [io]
 */
export async function run(argv, io = {}) {
  const { fetcher = globalThis.fetch, env = process.env, timeoutMs = 10_000 } = io;
  const stdout = io.stdout ?? ((s) => process.stdout.write(`${s}\n`));
  const stderr = io.stderr ?? ((s) => process.stderr.write(`${s}\n`));
  const flags = { force: false, allowPrerelease: false };
  let tag,
    from,
    dataPath = DEFAULT_DATA;
  for (let i = 0; i < argv.length; i++) {
    const x = argv[i];
    if (x === "--force") flags.force = true;
    else if (x === "--allow-prerelease") flags.allowPrerelease = true;
    else if (x === "--from") from = argv[++i];
    else if (x === "--data") dataPath = argv[++i];
    else if (!x.startsWith("--") && !tag) tag = x;
    else {
      stderr(`unknown argument: ${x}`);
      return 1;
    }
  }
  if (!tag || !TAG_RE.test(tag)) {
    stderr(
      `usage: downloads:update v<x.y.z>[-rc.<n>] [--from <file>] [--force] [--allow-prerelease] (got "${tag ?? ""}")`,
    );
    return 1;
  }
  try {
    const before = readFileSync(dataPath, "utf8");
    const prevD = JSON.parse(before);
    let release;
    if (from) {
      release = JSON.parse(readFileSync(from, "utf8"));
    } else {
      const m = /^https:\/\/github\.com\/([^/]+)\/([^/]+?)\/?$/.exec(prevD.repo ?? "");
      if (!m) throw new UpdateError(`repo in downloads.json is not a GitHub URL: ${prevD.repo}`);
      const headers = { Accept: "application/vnd.github+json", "User-Agent": "flashtrans-landing-build" };
      if (env.GITHUB_TOKEN) headers.Authorization = `Bearer ${env.GITHUB_TOKEN}`;
      let res;
      let timer;
      try {
        const ctrl = new AbortController();
        const timeout = new Promise((_, reject) => {
          timer = setTimeout(() => {
            ctrl.abort();
            reject(new Error(`timeout after ${timeoutMs} ms`));
          }, timeoutMs);
        });
        const ask = fetcher(`https://api.github.com/repos/${m[1]}/${m[2]}/releases/tags/${tag}`, {
          headers,
          signal: ctrl.signal,
        });
        res = await Promise.race([ask, timeout]);
      } catch (e) {
        throw new UpdateError(
          `could not reach the GitHub API: ${e instanceof Error ? e.message : "network error"}`,
        );
      } finally {
        clearTimeout(timer);
      }
      if (res.status !== 200) throw new UpdateError(`GitHub API answered HTTP ${res.status} for ${tag}`);
      release = await res.json();
    }
    if (release?.tag_name !== tag)
      throw new UpdateError(`release tag "${release?.tag_name}" does not match ${tag}`);
    const warnings = [];
    const next = downloadsFromRelease(release, prevD, { warn: (m) => warnings.push(m) });
    checkVersionMove(prevD.version, next.version, flags);
    for (const w of warnings) stderr(`warning: ${w}`);
    const text = serialize(next);
    if (text !== before) writeFileSync(dataPath, text);
    stdout(
      `downloads.json: ${next.version} (${next.files.length} files)${text === before ? ", unchanged" : ""}`,
    );
    return 0;
  } catch (e) {
    stderr(`downloads:update failed: ${e instanceof Error ? e.message : String(e)}`);
    return 1;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = await run(process.argv.slice(2));
}
