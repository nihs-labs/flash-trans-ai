// SPEC-056 §4.6 (AC-056-36..41, 75): dang danh muc / chinh sach phien ban / goi tu dien len cac release cua repo cong khai.
// Chay boi workflow (GITHUB_TOKEN, `gh` co san), khong can `gh` tren may dev. Moi lenh mac dinh la --dry-run (0 lenh ghi);
// chi `--go` moi ghi. `gh` va `fetch` duoc tiem vao de test.
//   catalog         --source <file> [--key-id id]        CATALOG_SIGNING_KEY (base64 seed)
//   version-policy  --source <file> [--key-id id]        CATALOG_SIGNING_KEY
//   dict            --version <ver> --pack-dir <dir> --artifacts-dir <dir>   (manifest da ky boi contentpub)
//   init-manifests                                        tao release `manifests` neu chua co
import {
  createPrivateKey,
  createPublicKey,
  createHash,
  sign as edSign,
  verify as edVerify,
} from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { isMain } from "./common.mjs";
import { RELEASE_REPO, loadTestKeys } from "./check-env.mjs";
import { ghRunner } from "./publish.mjs";

export const MANIFESTS = "manifests";
export const INIT_NOTES =
  "Static manifests for FlashTransAI (catalog, version policy, content manifest, release notes). Do not delete.";
export const MAX_FILE_BYTES = 2_000_000_000;
export const names = {
  catalog: "catalog.signed.json",
  policy: "version-policy.signed.json",
  dict: "content-dictionary.manifest.signed.json",
};
const PKCS8 = Buffer.from("302e020100300506032b657004220420", "hex");
const WRITE = new Set(["upload", "create", "edit", "delete"]);

export const urlOf = (repo, tag, file) => `https://github.com/${repo}/releases/download/${tag}/${file}`;
export const sha256Hex = (b) => createHash("sha256").update(b).digest("hex");

function keyObjects(seedB64) {
  const seed = Buffer.from(String(seedB64 ?? "").trim(), "base64");
  if (seed.length !== 32) throw new Error("CATALOG_SIGNING_KEY: can 32 byte base64");
  const priv = createPrivateKey({ key: Buffer.concat([PKCS8, seed]), format: "der", type: "pkcs8" });
  const pub = createPublicKey(priv);
  return { priv, pub, raw: pub.export({ format: "der", type: "spki" }).subarray(-32) };
}

/** Phong bi { key_id, payload(b64), signature(b64) } giong `CatalogSigner::sign`. */
export function signEnvelope(payload, seedB64, keyId = "release-1") {
  const { priv } = keyObjects(seedB64);
  const bytes = Buffer.from(JSON.stringify(payload));
  return {
    key_id: keyId,
    payload: bytes.toString("base64"),
    signature: edSign(null, bytes, priv).toString("base64"),
  };
}

export function openEnvelope(text, seedB64) {
  const env = JSON.parse(text);
  const { pub } = keyObjects(seedB64);
  const payload = Buffer.from(env.payload, "base64");
  if (!edVerify(null, payload, pub, Buffer.from(env.signature, "base64")))
    throw new Error("chu ky khong hop le");
  return JSON.parse(payload.toString("utf8"));
}

/** Boc `gh` de ghi lai va chan mot so lenh theo yeu cau. */
function tracked(gh) {
  const log = [];
  const run = (args, opts) => {
    log.push(args);
    return gh(args, opts);
  };
  run.log = log;
  run.writes = () => log.filter((a) => WRITE.has(a[1]));
  return run;
}

async function published(fetchFn, repo, file) {
  const r = await fetchFn(urlOf(repo, MANIFESTS, file));
  if (r.status === 404) return null;
  if (r.status !== 200) throw new Error(`${file}: HTTP ${r.status}`);
  return Buffer.from(r.body).toString("utf8");
}

function manifestsExists(gh, repo) {
  try {
    gh(["release", "view", MANIFESTS, "--repo", repo, "--json", "isPrerelease"]);
    return true;
  } catch (e) {
    if (/not found/i.test(String(e.message))) return false;
    throw e;
  }
}

function ensureTestKeyRefused(seedB64, root) {
  const { raw } = keyObjects(seedB64);
  if (loadTestKeys(root).some((k) => k.key.equals(raw))) throw new Error("khoa ky la khoa TEST: tu choi");
}

function upload(gh, repo, tag, file) {
  gh(["release", "upload", tag, file, "--clobber", "--repo", repo]);
}

function ensureManifests(gh, repo, out) {
  if (manifestsExists(gh, repo)) return false;
  out.push("khoi tao lan dau: tao release manifests (prerelease)");
  return true;
}

function createManifests(gh, repo) {
  gh([
    "release",
    "create",
    MANIFESTS,
    "--prerelease",
    "--latest=false",
    "--title",
    MANIFESTS,
    "--notes",
    INIT_NOTES,
    "--repo",
    repo,
  ]);
}

/** Dang mot phong bi len manifests, tai lai qua URL cong khai de kiem. */
async function pushEnvelope({ gh, fetchFn, repo, file, env, check, workdir }) {
  const tmp = join(workdir, file);
  (await import("node:fs")).writeFileSync(tmp, JSON.stringify(env));
  upload(gh, repo, MANIFESTS, tmp);
  const text = await published(fetchFn, repo, file);
  if (!text || !check(text)) throw new Error(`${file}: tai lai tu URL cong khai khong khop`);
}

async function nextVersion(fetchFn, repo, file, field, seed, embedded) {
  const text = await published(fetchFn, repo, file);
  if (text === null) return { current: null, next: embedded };
  const cur = openEnvelope(text, seed)[field];
  return { current: cur, next: cur + 1 };
}

const embeddedCatalogVersion = (root) => {
  try {
    return (
      JSON.parse(readFileSync(join(root, "src-tauri/resources/model-catalog.json"), "utf8")).catalog_version +
      1
    );
  } catch {
    return 1;
  }
};

function validateCatalogSource(src) {
  const errs = [];
  if (src.schema !== 2 && src.schema !== 3) errs.push("schema phai la 2");
  if (!Array.isArray(src.models) || !src.models.length) errs.push("khong co model");
  for (const m of src.models ?? []) {
    for (const f of m.files ?? []) {
      if (!/^[0-9a-f]{64}$/.test(f.sha256 ?? "")) errs.push(`${m.id}/${f.path}: sha256 sai`);
      for (const u of f.urls ?? []) {
        if (!u.startsWith("https://")) errs.push(`${m.id}: URL khong https`);
        if (/huggingface\.co|hf\.co/.test(u) && !/\/resolve\/[0-9a-f]{40}\//.test(u))
          errs.push(`${m.id}: URL HF phai ghim theo commit /resolve/<sha>/`);
      }
    }
  }
  return errs;
}

export async function publishCatalog({
  source,
  go,
  gh: ghRaw,
  fetchFn,
  env = process.env,
  repo = RELEASE_REPO,
  root,
  keyId = "release-1",
  workdir,
  log = console.log,
}) {
  const gh = tracked(ghRaw);
  const seed = env.CATALOG_SIGNING_KEY;
  if (!seed) throw new Error("thieu CATALOG_SIGNING_KEY");
  ensureTestKeyRefused(seed, root);
  const src = JSON.parse(readFileSync(source, "utf8"));
  const errs = validateCatalogSource(src);
  if (errs.length) throw new Error(errs.join("; "));
  const { current, next } = await nextVersion(
    fetchFn,
    repo,
    names.catalog,
    "catalog_version",
    seed,
    embeddedCatalogVersion(root),
  );
  if (src.catalog_version !== undefined && current !== null && src.catalog_version <= current) {
    throw new Error(`catalog_version ${src.catalog_version} <= ban dang dang ${current}`);
  }
  const payload = { ...src, schema: 3, kind: "model-catalog", catalog_version: next };
  const envelope = signEnvelope(payload, seed, keyId);
  const old = current === null ? null : openEnvelope(await published(fetchFn, repo, names.catalog), seed);
  const changed = (payload.models ?? [])
    .filter((m) => {
      const o = old?.models?.find((x) => x.id === m.id);
      return o && JSON.stringify(o.files?.map((f) => f.urls)) !== JSON.stringify(m.files?.map((f) => f.urls));
    })
    .map((m) => m.id);
  const lines = [
    `catalog_version: ${next}`,
    `models: ${payload.models.length}`,
    `model doi URL: ${changed.join(", ") || "(khong)"}`,
    `sha256: ${sha256Hex(JSON.stringify(envelope))}`,
  ];
  const needInit = ensureManifests(gh, repo, lines);
  lines.forEach((l) => log(l));
  if (!go) return { lines, ghLog: gh.log };
  if (needInit) createManifests(gh, repo);
  await pushEnvelope({
    gh,
    fetchFn,
    repo,
    file: names.catalog,
    env: envelope,
    workdir,
    check: (t) => openEnvelope(t, seed).catalog_version === next,
  });
  return { lines, ghLog: gh.log, version: next };
}

export async function publishPolicy({
  source,
  go,
  gh: ghRaw,
  fetchFn,
  env = process.env,
  repo = RELEASE_REPO,
  root,
  keyId = "release-1",
  workdir,
  now = () => new Date().toISOString(),
  log = console.log,
}) {
  const gh = tracked(ghRaw);
  const seed = env.CATALOG_SIGNING_KEY;
  if (!seed) throw new Error("thieu CATALOG_SIGNING_KEY");
  ensureTestKeyRefused(seed, root);
  const src = JSON.parse(readFileSync(source, "utf8"));
  if (!(src.min_supported && src.latest)) throw new Error("thieu latest / min_supported");
  const cmp = (a, b) =>
    a
      .split(".")
      .map(Number)
      .reduce((r, x, i) => r || x - Number(b.split(".")[i]), 0);
  if (cmp(src.min_supported, src.latest) > 0) throw new Error("min_supported > latest");
  const rel = JSON.parse(gh(["release", "view", `v${src.latest}`, "--repo", repo, "--json", "isDraft"]));
  if (rel.isDraft) throw new Error(`v${src.latest} con la ban nhap`);
  const { next } = await nextVersion(fetchFn, repo, names.policy, "policy_version", seed, 1);
  const payload = {
    kind: "version-policy",
    schema: 1,
    policy_version: next,
    issued_at: now(),
    latest: src.latest,
    min_supported: src.min_supported,
    blocked: src.blocked ?? [],
    check_interval_hours: src.check_interval_hours ?? 6,
    messages: src.messages ?? {},
  };
  const envelope = signEnvelope(payload, seed, keyId);
  const lines = [`policy_version: ${next}`, `latest: ${src.latest}`, `min_supported: ${src.min_supported}`];
  const needInit = ensureManifests(gh, repo, lines);
  lines.forEach((l) => log(l));
  if (!go) return { lines, ghLog: gh.log };
  if (needInit) createManifests(gh, repo);
  await pushEnvelope({
    gh,
    fetchFn,
    repo,
    file: names.policy,
    env: envelope,
    workdir,
    check: (t) => openEnvelope(t, seed).policy_version === next,
  });
  return { lines, ghLog: gh.log, version: next };
}

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)],
  );
}

export async function publishDict({
  version,
  packDir,
  artifactsDir,
  go,
  gh: ghRaw,
  fetchFn,
  repo = RELEASE_REPO,
  log = console.log,
}) {
  const gh = tracked(ghRaw);
  const errs = [];
  const licenses = existsSync(join(packDir, "LICENSES"))
    ? walk(join(packDir, "LICENSES")).map((f) => relative(packDir, f))
    : [];
  if (!licenses.length) errs.push("goi thieu LICENSES/");
  const files = walk(artifactsDir).map((f) => ({
    path: f,
    rel: relative(artifactsDir, f),
    size: statSync(f).size,
  }));
  for (const f of [
    ...files,
    ...walk(packDir).map((p) => ({ rel: relative(packDir, p), size: statSync(p).size })),
  ]) {
    if (f.size > MAX_FILE_BYTES) errs.push(`${f.rel}: > 2 GB`);
    if (f.rel.endsWith(".tsv.zst")) errs.push(`${f.rel}: tep .tsv.zst khong duoc dang`);
    if (/(^|\/)data\//.test(f.rel)) errs.push(`${f.rel}: duong dan chua data/`);
  }
  const manifest = files.find((f) => f.rel === names.dict);
  if (!manifest) errs.push(`thieu ${names.dict} trong artifacts-dir`);
  const assets = files
    .filter((f) => f !== manifest)
    .map((f) => ({ ...f, sha: sha256Hex(readFileSync(f.path)) }));
  const lines = [...assets.map((a) => `${a.rel} ${a.size} ${a.sha}`), `LICENSES: ${licenses.join(", ")}`];
  lines.forEach((l) => log(l));
  if (errs.length) throw new Error(errs.join("; "));
  if (!go) return { lines, ghLog: gh.log };
  const tag = `dict-${version}`;
  const needInit = !manifestsExists(gh, repo);
  gh([
    "release",
    "create",
    tag,
    "--prerelease",
    "--latest=false",
    "--title",
    tag,
    "--notes",
    `Dictionary pack ${version}`,
    "--repo",
    repo,
    ...assets.map((a) => a.path),
  ]);
  for (const a of assets) {
    const r = await fetchFn(urlOf(repo, tag, a.rel));
    if (r.status !== 200 || sha256Hex(Buffer.from(r.body)) !== a.sha)
      throw new Error(`${a.rel}: tai lai khong khop, khong dang manifest`);
  }
  if (needInit) createManifests(gh, repo);
  upload(gh, repo, MANIFESTS, manifest.path);
  return { lines, ghLog: gh.log };
}

export function initManifests({ go, gh: ghRaw, repo = RELEASE_REPO, log = console.log }) {
  const gh = tracked(ghRaw);
  if (manifestsExists(gh, repo)) {
    log("manifests da co");
    return { created: false, ghLog: gh.log };
  }
  log("khoi tao lan dau: tao release manifests (prerelease)");
  if (go) createManifests(gh, repo);
  return { created: go, ghLog: gh.log };
}

if (isMain(import.meta.url)) {
  const [cmd, ...rest] = process.argv.slice(2);
  const opt = (n) => rest[rest.indexOf(`--${n}`) + 1];
  const go = rest.includes("--go");
  const root = join(import.meta.dirname, "..", "..");
  const gh = ghRunner();
  const fetchFn = async (u) => {
    const r = await fetch(u, { redirect: "follow" });
    return { status: r.status, body: Buffer.from(await r.arrayBuffer()) };
  };
  const workdir = process.env.RUNNER_TEMP ?? "/tmp";
  try {
    if (cmd === "catalog")
      await publishCatalog({
        source: opt("source"),
        go,
        gh,
        fetchFn,
        root,
        keyId: opt("key-id") ?? "release-1",
        workdir,
      });
    else if (cmd === "version-policy")
      await publishPolicy({
        source: opt("source"),
        go,
        gh,
        fetchFn,
        root,
        keyId: opt("key-id") ?? "release-1",
        workdir,
      });
    else if (cmd === "dict")
      await publishDict({
        version: opt("version"),
        packDir: opt("pack-dir"),
        artifactsDir: opt("artifacts-dir"),
        go,
        gh,
        fetchFn,
      });
    else if (cmd === "init-manifests") initManifests({ go, gh });
    else throw new Error("lenh: catalog | version-policy | dict | init-manifests");
  } catch (e) {
    console.error(String(e.message ?? e));
    process.exit(1);
  }
}
