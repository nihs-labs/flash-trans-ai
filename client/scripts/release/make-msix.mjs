// SPEC-057 §4.1: đóng gói MSIX (bản Microsoft Store) từ cây NSIS đã cài im lặng.
// Usage:
//   node scripts/release/make-msix.mjs --version <semver> --manifest-only <AppxManifest.xml>      (chỉ sinh manifest, AC-057-01)
//   node scripts/release/make-msix.mjs --version <semver> --nsis-dir <cây NSIS> --out <file.msix> [--stage <thư mục dàn>]
//   node scripts/release/make-msix.mjs --compare <cây NSIS> <thư mục makeappx unpack>            (AC-057-05)
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { exitWith, isMain, repoRoot } from "./common.mjs";
import { escapeXml, findAll, parseXml } from "./xml-lite.mjs";

export const IDENTITY_PATH = "src-tauri/windows/store/identity.json";
export const TEMPLATE_PATH = "src-tauri/windows/store/AppxManifest.template.xml";
/** AC-057-09: định danh Store đã giữ trên Partner Center. */
export const EXPECTED_NAME = "NihsLabs.FlashTransAI";
export const PUBLISHER_RE = /^CN=[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$/;
/** Ảnh manifest tham chiếu → kích thước pixel đúng tên (AC-057-04). */
export const ASSETS = {
  "StoreLogo.png": 50,
  "Square44x44Logo.png": 44,
  "Square150x150Logo.png": 150,
};
/** Chỉ bộ gỡ của NSIS không vào gói (AC-057-05). */
export const NSIS_ONLY_FILES = ["uninstall.exe"];
const DESCRIPTION = "Realtime offline screen translator (Vietnamese / English / Japanese)";

const norm = (p) => p.split(sep).join("/");

export const loadIdentity = (root = repoRoot) => JSON.parse(readFileSync(join(root, IDENTITY_PATH), "utf8"));

/** Pure (AC-057-09). → danh sách lỗi, mỗi lỗi nêu trường. */
export function checkIdentity(id) {
  const problems = [];
  if (id?.name !== EXPECTED_NAME)
    problems.push(
      `identity.json: name = ${JSON.stringify(id?.name)}, phải là ${EXPECTED_NAME} (định danh Store đã giữ)`,
    );
  if (typeof id?.publisher !== "string" || !PUBLISHER_RE.test(id.publisher))
    problems.push(
      `identity.json: publisher = ${JSON.stringify(id?.publisher)} không khớp ${PUBLISHER_RE} (CN=<GUID hoa>)`,
    );
  for (const f of ["publisherDisplayName", "displayName"])
    if (typeof id?.[f] !== "string" || !id[f].trim()) problems.push(`identity.json: thiếu trường ${f}`);
  return problems;
}

/**
 * Pure (AC-057-03). `X.Y.Z` → `X.Y.Z.0` (Store đòi phần thứ tư = 0). Pre-release, build metadata, thiếu / thừa phần,
 * phần ngoài 0..65535 → ném lỗi nêu giá trị sai.
 */
export function toMsixVersion(semver) {
  const s = String(semver);
  if (/^\d+\.\d+\.\d+-/.test(s)) throw new Error(`pre-release không lên Store: ${s}`);
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(s);
  if (!m) throw new Error(`phiên bản không hợp lệ cho Store (cần đúng 3 phần số X.Y.Z): ${s}`);
  for (const part of m.slice(1))
    if (Number(part) > 65535) throw new Error(`phiên bản không hợp lệ cho Store (mỗi phần 0..65535): ${s}`);
  return `${m[1]}.${m[2]}.${m[3]}.0`;
}

/** Phiên bản dùng cho gói chỉ để kiểm của tag pre-release (AC-057-28): bỏ hậu tố `-rc.N`. */
export const checkVersionOf = (semver) => String(semver).replace(/[-+].*$/, "");

/** Pure (AC-057-01). Điền mẫu manifest. */
export function renderManifest(identity, semver, template) {
  const values = {
    name: identity.name,
    publisher: identity.publisher,
    publisherDisplayName: identity.publisherDisplayName,
    displayName: identity.displayName,
    msixVersion: toMsixVersion(semver),
    description: DESCRIPTION,
  };
  const out = template.replace(/\{\{(\w+)\}\}/g, (_, k) => {
    if (!(k in values)) throw new Error(`mẫu manifest có chỗ trống lạ: {{${k}}}`);
    return escapeXml(values[k]);
  });
  parseXml(out); // phải là XML hợp lệ
  return out;
}

/** Đường dẫn ảnh manifest tham chiếu (AC-057-04). */
export function manifestAssetPaths(manifestXml) {
  const root = parseXml(manifestXml);
  const paths = [];
  for (const el of findAll(root, "Logo")) paths.push(el.text.trim());
  for (const el of findAll(root, "uap:VisualElements"))
    for (const a of ["Square150x150Logo", "Square44x44Logo"]) if (el.attrs[a]) paths.push(el.attrs[a]);
  return paths.map((p) => p.replace(/\\/g, "/"));
}

/** Pure: kích thước pixel từ header IHDR của PNG, hoặc null. */
export function readPngSize(buf) {
  if (buf.length < 24 || buf.toString("latin1", 1, 4) !== "PNG" || buf.toString("latin1", 12, 16) !== "IHDR")
    return null;
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}

/**
 * Pure (AC-057-04). `read(rel)` → Buffer | null (thư mục dàn). Mỗi ảnh tham chiếu phải tồn tại, là PNG và có
 * kích thước đúng tên.
 */
export function checkAssets(manifestXml, read) {
  const problems = [];
  for (const rel of manifestAssetPaths(manifestXml)) {
    const buf = read(rel);
    if (!buf) {
      problems.push(`${rel}: ảnh manifest tham chiếu không có trong thư mục dàn`);
      continue;
    }
    const size = readPngSize(buf);
    if (!size) {
      problems.push(`${rel}: không phải PNG hợp lệ`);
      continue;
    }
    const want = ASSETS[rel.split("/").pop()];
    if (want === undefined) problems.push(`${rel}: ảnh lạ, không có kích thước chuẩn`);
    else if (size.width !== want || size.height !== want)
      problems.push(`${rel}: ${size.width}×${size.height}, cần ${want}×${want}`);
  }
  return problems;
}

/** Pure (AC-057-05). `nsis` / `msix` = { rel: sha256 }. Lệch → danh sách lỗi nêu tệp. */
export function compareTrees(nsis, msix) {
  const problems = [];
  const extra = (rel) =>
    /^(AppxManifest\.xml|AppxBlockMap\.xml|\[Content_Types\]\.xml|AppxSignature\.p7x)$/.test(rel) ||
    rel.startsWith("Assets/");
  for (const [rel, sha] of Object.entries(nsis)) {
    if (NSIS_ONLY_FILES.includes(rel.toLowerCase())) {
      if (rel in msix) problems.push(`${rel}: bộ gỡ của NSIS không được có trong gói`);
      continue;
    }
    if (!(rel in msix)) problems.push(`${rel}: có trong cây NSIS nhưng thiếu trong gói`);
    else if (msix[rel] !== sha) problems.push(`${rel}: sha256 khác cây NSIS`);
  }
  for (const rel of Object.keys(msix))
    if (!(rel in nsis) && !extra(rel)) problems.push(`${rel}: tệp thừa trong gói (không có trong cây NSIS)`);
  return problems;
}

function walk(dir, out = []) {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
}

export function hashTree(dir) {
  const out = {};
  for (const f of walk(dir))
    out[norm(relative(dir, f))] = createHash("sha256").update(readFileSync(f)).digest("hex");
  return out;
}

/**
 * Pure (AC-057-08). Tìm `makeappx.exe` trong Windows SDK mới nhất. `exists(p)` / `list(dir)` tiêm được.
 * Trả { path } hoặc { tried: [...] }.
 */
export function findMakeAppx({
  env = process.env,
  exists = existsSync,
  list = (d) => (existsSync(d) ? readdirSync(d) : []),
} = {}) {
  const tried = [];
  const kits = [
    env["ProgramFiles(x86)"] && join(env["ProgramFiles(x86)"], "Windows Kits", "10", "bin"),
    env.ProgramFiles && join(env.ProgramFiles, "Windows Kits", "10", "bin"),
  ].filter(Boolean);
  const ver = (v) => v.split(".").map(Number);
  const cmp = (a, b) => {
    const [x, y] = [ver(a), ver(b)];
    for (let i = 0; i < Math.max(x.length, y.length); i++)
      if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) - (y[i] ?? 0);
    return 0;
  };
  for (const bin of kits) {
    const versions = list(bin)
      .filter((v) => /^10\.\d+\.\d+\.\d+$/.test(v))
      .sort(cmp)
      .reverse();
    for (const v of versions) {
      const p = join(bin, v, "x64", "makeappx.exe");
      tried.push(p);
      if (exists(p)) return { path: p };
    }
    tried.push(join(bin, "<phiên bản>", "x64", "makeappx.exe"));
  }
  if (!kits.length) tried.push("%ProgramFiles(x86)%\\Windows Kits\\10\\bin\\<phiên bản>\\x64\\makeappx.exe");
  return { tried };
}

/** Dàn thư mục: cây NSIS (trừ bộ gỡ) + Assets + AppxManifest.xml. → đường dẫn manifest. */
export function stage({ nsisDir, stageDir, iconsDir, manifestXml }) {
  rmSync(stageDir, { recursive: true, force: true });
  mkdirSync(stageDir, { recursive: true });
  for (const f of walk(nsisDir)) {
    const rel = norm(relative(nsisDir, f));
    if (NSIS_ONLY_FILES.includes(rel.toLowerCase())) continue;
    const to = join(stageDir, rel);
    mkdirSync(dirname(to), { recursive: true });
    copyFileSync(f, to);
  }
  mkdirSync(join(stageDir, "Assets"), { recursive: true });
  for (const name of Object.keys(ASSETS)) {
    const from = join(iconsDir, name);
    if (existsSync(from)) copyFileSync(from, join(stageDir, "Assets", name));
  }
  writeFileSync(join(stageDir, "AppxManifest.xml"), manifestXml);
}

/** AC-057-08: `makeappx pack`; không thấy makeappx → ném lỗi nêu đường dẫn đã thử. */
export function pack({ stageDir, out, finder = findMakeAppx, run = execFileSync }) {
  const found = finder();
  if (!found.path)
    throw new Error(`không tìm thấy makeappx.exe (Windows SDK). Đã thử:\n  ${found.tried.join("\n  ")}`);
  mkdirSync(dirname(out), { recursive: true });
  run(found.path, ["pack", "/o", "/d", stageDir, "/p", out], { stdio: "inherit" });
}

/** Chạy makeappx / công cụ từ PATH khi không có SDK ở chỗ chuẩn (test dùng `makeappx` giả trên PATH). */
export function finderWithPath({ env = process.env, exists = existsSync, list } = {}) {
  const sdk = findMakeAppx({ env, exists, list });
  if (sdk.path) return sdk;
  for (const dir of String(env.PATH ?? "")
    .split(process.platform === "win32" ? ";" : ":")
    .filter(Boolean)) {
    for (const n of ["makeappx.exe", "makeappx"]) {
      const p = join(dir, n);
      sdk.tried.push(p);
      if (exists(p)) return { path: p };
    }
  }
  return sdk;
}

function main() {
  const args = process.argv.slice(2);
  const opt = (n) => (args.includes(n) ? args[args.indexOf(n) + 1] : null);
  const root = repoRoot;
  if (args[0] === "--compare") {
    const problems = compareTrees(hashTree(args[1]), hashTree(args[2]));
    return exitWith(problems, "gói MSIX có đúng nội dung cây NSIS (sha256, AC-057-05)");
  }
  // `--check` (AC-057-28): gói chỉ để kiểm của tag pre-release, manifest mang phiên bản chính thức tương ứng.
  const version =
    opt("--version") && (args.includes("--check") ? checkVersionOf(opt("--version")) : opt("--version"));
  if (!version) {
    console.error(
      "usage: make-msix.mjs --version <semver> (--manifest-only <file> | --nsis-dir <dir> --out <file.msix>)",
    );
    process.exit(2);
  }
  const identity = loadIdentity(root);
  const idProblems = checkIdentity(identity);
  if (idProblems.length) return exitWith(idProblems, "");
  let manifest;
  try {
    manifest = renderManifest(identity, version, readFileSync(join(root, TEMPLATE_PATH), "utf8"));
  } catch (e) {
    return exitWith([e.message], "");
  }
  if (opt("--manifest-only")) {
    writeFileSync(opt("--manifest-only"), manifest);
    console.log(`✓ manifest ${toMsixVersion(version)} → ${opt("--manifest-only")}`);
    return;
  }
  const nsisDir = opt("--nsis-dir");
  const out = opt("--out");
  if (!nsisDir || !out) {
    console.error("thiếu --nsis-dir / --out");
    process.exit(2);
  }
  const stageDir = opt("--stage") ?? `${out}.stage`;
  stage({ nsisDir, stageDir, iconsDir: join(root, "src-tauri", "icons"), manifestXml: manifest });
  const problems = checkAssets(manifest, (rel) => {
    const p = join(stageDir, rel);
    return existsSync(p) ? readFileSync(p) : null;
  });
  if (problems.length) return exitWith(problems, "");
  try {
    pack({ stageDir, out, finder: finderWithPath });
  } catch (e) {
    return exitWith([e.message], "");
  }
  console.log(`✓ ${out} (${statSync(out).size} byte)`);
}

if (isMain(import.meta.url)) main();
