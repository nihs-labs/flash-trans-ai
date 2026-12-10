// SPEC-056 §4.6: `gh` va `fetch` gia (khong mang that).
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { describe, expect, it } from "vitest";
import { generateKeyPairSync } from "node:crypto";
import {
  initManifests,
  names,
  openEnvelope,
  publishCatalog,
  publishDict,
  publishPolicy,
  sha256Hex,
  signEnvelope,
  urlOf,
  INIT_NOTES,
} from "./publish-manifests.mjs";

const REPO = "nihs-labs/flash-trans-ai";
const SEED = Buffer.alloc(32, 9).toString("base64");
const root = join(import.meta.dirname, "..", "..");
const sha = "a".repeat(64);
const commit = "b".repeat(40);

/** `gh` gia: nho lenh, giu release / tep tren "GitHub". */
function fake({ hasManifests = true, drafts = [], published: pub = {} } = {}) {
  const st = {
    cmds: [],
    releases: new Set(hasManifests ? ["manifests"] : []),
    files: new Map(),
    drafts: new Set(drafts),
  };
  for (const [k, v] of Object.entries(pub)) st.files.set(`manifests/${k}`, Buffer.from(v));
  const gh = (args) => {
    st.cmds.push(args);
    const [a, b, tag] = args;
    if (a === "release" && b === "view") {
      if (!st.releases.has(tag) && !tag.startsWith("v")) throw new Error("release not found");
      return JSON.stringify({ isPrerelease: true, isDraft: st.drafts.has(tag) });
    }
    if (a === "release" && b === "create") {
      st.releases.add(tag);
      for (const f of args.filter((x, i) => i > 3 && x.startsWith("/")))
        st.files.set(`${tag}/${basename(f)}`, readFileSync(f));
      return "";
    }
    if (a === "release" && b === "upload") {
      st.files.set(`${tag}/${basename(args[3])}`, readFileSync(args[3]));
      return "";
    }
    return "";
  };
  const fetchFn = async (url) => {
    const m = url.match(/releases\/download\/([^/]+)\/(.+)$/);
    const body = st.files.get(`${m[1]}/${m[2]}`);
    return body ? { status: 200, body } : { status: 404, body: Buffer.alloc(0) };
  };
  return { st, gh, fetchFn };
}
const writes = (st) => st.cmds.filter((c) => ["upload", "create", "edit", "delete"].includes(c[1]));
const tmp = () => mkdtempSync(join(tmpdir(), "pm-"));
const quiet = () => {};

function catalogSource(dir, version) {
  const p = join(dir, "src.json");
  const url = `https://huggingface.co/x/y/resolve/${commit}/m.gguf`;
  writeFileSync(
    p,
    JSON.stringify({
      schema: 2,
      catalog_version: version,
      allowed_hosts: ["huggingface.co"],
      models: [{ id: "a", files: [{ path: "m.gguf", sha256: sha, urls: [url] }] }],
    }),
  );
  return p;
}
const env = { CATALOG_SIGNING_KEY: SEED };
const oldCatalog = (v) =>
  JSON.stringify(signEnvelope({ schema: 3, kind: "model-catalog", catalog_version: v, models: [] }, SEED));

describe("publish-catalog", () => {
  it("AC-056-36: dry-run prints the statement, next version, and issues no write command", async () => {
    const d = tmp();
    const f = fake({ published: { [names.catalog]: oldCatalog(12) } });
    const r = await publishCatalog({
      source: catalogSource(d, undefined),
      go: false,
      gh: f.gh,
      fetchFn: f.fetchFn,
      env,
      root,
      workdir: d,
      log: quiet,
    });
    expect(r.lines.join("\n")).toMatch(/catalog_version: 13/);
    expect(writes(f.st)).toEqual([]);
  });

  it("AC-056-37: --go uploads exactly once with --clobber and verifies the public copy", async () => {
    const d = tmp();
    const f = fake({ published: { [names.catalog]: oldCatalog(12) } });
    await publishCatalog({
      source: catalogSource(d, undefined),
      go: true,
      gh: f.gh,
      fetchFn: f.fetchFn,
      env,
      root,
      workdir: d,
      log: quiet,
    });
    const up = writes(f.st);
    expect(up).toHaveLength(1);
    expect(up[0].slice(0, 3)).toEqual(["release", "upload", "manifests"]);
    expect(up[0]).toContain("--clobber");
    expect(up[0].slice(-2)).toEqual(["--repo", REPO]);
    expect(openEnvelope(f.st.files.get(`manifests/${names.catalog}`).toString(), SEED).catalog_version).toBe(
      13,
    );
  });

  it("AC-056-38: a stale version, a TEST key or a missing key stops with no write", async () => {
    const d = tmp();
    const f = fake({ published: { [names.catalog]: oldCatalog(12) } });
    const base = { go: true, gh: f.gh, fetchFn: f.fetchFn, root, workdir: d, log: quiet };
    await expect(publishCatalog({ ...base, source: catalogSource(d, 12), env })).rejects.toThrow(
      /catalog_version/,
    );
    await expect(publishCatalog({ ...base, source: catalogSource(d, undefined), env: {} })).rejects.toThrow(
      /CATALOG_SIGNING_KEY/,
    );
    const testPub = JSON.parse(readFileSync(join(root, "contract/keys/test-ed25519.json"), "utf8"));
    const seed = testPub.seed_b64 ?? testPub.private_b64;
    if (seed)
      await expect(
        publishCatalog({ ...base, source: catalogSource(d, undefined), env: { CATALOG_SIGNING_KEY: seed } }),
      ).rejects.toThrow(/TEST/);
    expect(writes(f.st)).toEqual([]);
  });

  it("AC-056-75: first publish creates manifests as a prerelease with a fixed note before upload", async () => {
    const d = tmp();
    const f = fake({ hasManifests: false });
    await publishCatalog({
      source: catalogSource(d, undefined),
      go: true,
      gh: f.gh,
      fetchFn: f.fetchFn,
      env,
      root,
      workdir: d,
      log: quiet,
    });
    const w = writes(f.st);
    expect(w[0]).toEqual([
      "release",
      "create",
      "manifests",
      "--prerelease",
      "--latest=false",
      "--title",
      "manifests",
      "--notes",
      INIT_NOTES,
      "--repo",
      REPO,
    ]);
    expect(w[1][1]).toBe("upload");
    const dry = fake({ hasManifests: false });
    const r = await publishCatalog({
      source: catalogSource(d, undefined),
      go: false,
      gh: dry.gh,
      fetchFn: dry.fetchFn,
      env,
      root,
      workdir: d,
      log: quiet,
    });
    expect(r.lines.join("\n")).toMatch(/khoi tao lan dau/);
    expect(writes(dry.st)).toEqual([]);
    const again = fake({});
    expect(initManifests({ go: true, gh: again.gh, log: quiet }).created).toBe(false);
    expect(writes(again.st)).toEqual([]);
  });
});

describe("publish-version-policy", () => {
  const src = (d, over = {}) => {
    const p = join(d, "p.json");
    writeFileSync(p, JSON.stringify({ latest: "0.2.0", min_supported: "0.1.0", ...over }));
    return p;
  };
  const oldPolicy = JSON.stringify(
    signEnvelope({ kind: "version-policy", schema: 1, policy_version: 4 }, SEED),
  );

  it("AC-056-39: policy_version = published + 1, latest must be a published release, one upload on --go", async () => {
    const d = tmp();
    const f = fake({ published: { [names.policy]: oldPolicy } });
    const base = { gh: f.gh, fetchFn: f.fetchFn, env, root, workdir: d, log: quiet };
    await publishPolicy({ ...base, source: src(d), go: false });
    expect(writes(f.st)).toEqual([]);
    await publishPolicy({ ...base, source: src(d), go: true });
    expect(writes(f.st)).toHaveLength(1);
    expect(writes(f.st)[0].slice(0, 5)).toEqual([
      "release",
      "upload",
      "manifests",
      expect.stringContaining(names.policy),
      "--clobber",
    ]);
    expect(openEnvelope(f.st.files.get(`manifests/${names.policy}`).toString(), SEED).policy_version).toBe(5);
    const g = fake({ drafts: ["v0.2.0"], published: { [names.policy]: oldPolicy } });
    await expect(
      publishPolicy({ ...base, gh: g.gh, fetchFn: g.fetchFn, source: src(d), go: true }),
    ).rejects.toThrow(/nhap/);
    await expect(
      publishPolicy({ ...base, source: src(d, { min_supported: "0.3.0" }), go: true }),
    ).rejects.toThrow(/min_supported/);
  });
});

describe("publish-dict", () => {
  function pack(d, { license = true, extra = {} } = {}) {
    const packDir = join(d, "pack");
    const art = join(d, "art");
    mkdirSync(join(packDir, "LICENSES"), { recursive: true });
    mkdirSync(art, { recursive: true });
    if (license) writeFileSync(join(packDir, "LICENSES", "JMdict.txt"), "x");
    writeFileSync(join(art, "full-1.tar.zst"), "FULL");
    writeFileSync(join(art, names.dict), JSON.stringify({ k: 1 }));
    for (const [n, c] of Object.entries(extra)) writeFileSync(join(art, n), c);
    return { packDir, art };
  }

  it("AC-056-40: dry-run lists files with sha256 and LICENSES; refuses .tsv.zst or a missing LICENSES; writes nothing", async () => {
    const d = tmp();
    const ok = pack(d);
    const f = fake();
    const r = await publishDict({
      version: "1",
      packDir: ok.packDir,
      artifactsDir: ok.art,
      go: false,
      gh: f.gh,
      fetchFn: f.fetchFn,
      log: quiet,
    });
    expect(r.lines.join("\n")).toContain(sha256Hex("FULL"));
    expect(r.lines.join("\n")).toContain("LICENSES/JMdict.txt");
    const bad = pack(tmp(), { extra: { "x.tsv.zst": "t" } });
    await expect(
      publishDict({
        version: "1",
        packDir: bad.packDir,
        artifactsDir: bad.art,
        go: false,
        gh: f.gh,
        fetchFn: f.fetchFn,
        log: quiet,
      }),
    ).rejects.toThrow(/tsv\.zst/);
    const nolic = pack(tmp(), { license: false });
    await expect(
      publishDict({
        version: "1",
        packDir: nolic.packDir,
        artifactsDir: nolic.art,
        go: false,
        gh: f.gh,
        fetchFn: f.fetchFn,
        log: quiet,
      }),
    ).rejects.toThrow(/LICENSES/);
    expect(writes(f.st)).toEqual([]);
  });

  it("AC-056-41: --go creates dict-<ver>, verifies each file, and uploads the manifest last", async () => {
    const d = tmp();
    const p = pack(d);
    const f = fake();
    await publishDict({
      version: "1",
      packDir: p.packDir,
      artifactsDir: p.art,
      go: true,
      gh: f.gh,
      fetchFn: f.fetchFn,
      log: quiet,
    });
    const w = writes(f.st);
    expect(w[0].slice(0, 3)).toEqual(["release", "create", "dict-1"]);
    expect(w[0]).toContain("--prerelease");
    expect(w[0]).toContain("--latest=false");
    expect(w.at(-1).slice(0, 3)).toEqual(["release", "upload", "manifests"]);
    expect(w.at(-1)[3]).toContain(names.dict);
    // a corrupted public copy: manifest is never uploaded
    const g = fake();
    const bad = async (u) =>
      u.includes("full-1") ? { status: 200, body: Buffer.from("CORRUPT") } : g.fetchFn(u);
    await expect(
      publishDict({
        version: "1",
        packDir: p.packDir,
        artifactsDir: p.art,
        go: true,
        gh: g.gh,
        fetchFn: bad,
        log: quiet,
      }),
    ).rejects.toThrow(/khong khop/);
    expect(writes(g.st).some((c) => c[2] === "manifests")).toBe(false);
  });
});

it("envelope round trip uses the protocol format", () => {
  const e = signEnvelope({ a: 1 }, SEED, "k");
  expect(Object.keys(e).sort()).toEqual(["key_id", "payload", "signature"]);
  expect(openEnvelope(JSON.stringify(e), SEED)).toEqual({ a: 1 });
  expect(urlOf(REPO, "manifests", "x")).toBe(`https://github.com/${REPO}/releases/download/manifests/x`);
  void generateKeyPairSync;
});
