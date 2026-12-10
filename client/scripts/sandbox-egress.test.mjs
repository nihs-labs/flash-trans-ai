// SPEC-027 AC-027-38 / 39 / 41 / 43: the webview cannot reach out (CSP, built files,
// opener scope, no raw HTML of untrusted text).
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { RETIRED, checkBuildEnv } from "./release/check-env.mjs";
import { checkContents } from "./release/inspect-bundle.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const json = (p) => JSON.parse(readFileSync(join(root, p), "utf8"));

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
}

/** §6.4 */
const DIRECTIVES = {
  "default-src": ["'self'"],
  "script-src": ["'self'"],
  "style-src": ["'self'", "'unsafe-inline'"],
  "img-src": ["'self'", "asset:", "http://asset.localhost", "data:", "blob:"],
  "font-src": ["'self'"],
  "connect-src": ["ipc:", "http://ipc.localhost"],
  "object-src": ["'none'"],
  "frame-src": ["'none'"],
  "base-uri": ["'none'"],
  "form-action": ["'none'"],
};

function parseCsp(csp) {
  const out = {};
  for (const part of csp
    .split(";")
    .map((s) => s.trim())
    .filter(Boolean)) {
    const [name, ...vals] = part.split(/\s+/);
    out[name] = vals;
  }
  return out;
}

const ALLOWED_REMOTE = ["http://ipc.localhost", "http://asset.localhost"];
const DEV_EXTRA = ["http://localhost:1420", "ws://localhost:1421"];

function remoteTokens(csp, extra = []) {
  return csp
    .split(/[\s;]+/)
    .filter((t) => /^(https?:|wss?:)/.test(t) || t.includes("*"))
    .filter((t) => ![...ALLOWED_REMOTE, ...extra].includes(t));
}

describe("SPEC-027 CSP", () => {
  const conf = json("src-tauri/tauri.conf.json");

  it("AC-027-38: csp is set with exactly the directives of §6.4", () => {
    const csp = conf.app.security.csp;
    expect(csp).toBeTypeOf("string");
    expect(parseCsp(csp)).toEqual(DIRECTIVES);
  });

  it("AC-027-38: no http(s) / ws / * source except the two local Tauri hosts", () => {
    expect(remoteTokens(conf.app.security.csp)).toEqual([]);
  });

  it("AC-027-38: devCsp only adds localhost:1420 and ws://localhost:1421", () => {
    const dev = conf.app.security.devCsp;
    expect(dev).toBeTypeOf("string");
    expect(remoteTokens(dev, DEV_EXTRA)).toEqual([]);
    const prod = parseCsp(conf.app.security.csp);
    const d = parseCsp(dev);
    expect(Object.keys(d).sort()).toEqual(Object.keys(prod).sort());
    for (const [name, vals] of Object.entries(d)) {
      const extra = vals.filter((v) => !prod[name].includes(v));
      for (const e of extra) expect(DEV_EXTRA, `${name}: ${e}`).toContain(e);
    }
  });
});

describe("SPEC-027 opener", () => {
  const cap = json("src-tauri/capabilities/default.json");
  const ids = cap.permissions.map((p) => (typeof p === "string" ? p : p.identifier));

  it("AC-027-41: the webview has no opener permission at all", () => {
    expect(ids.filter((i) => i.startsWith("opener:"))).toEqual([]);
    expect(JSON.stringify(cap)).not.toContain("allow-open-url");
    expect(JSON.stringify(cap)).not.toMatch(/https?:\/\/\*/);
  });

  it("AC-027-41: links go through the Rust command that checks the parsed URL", () => {
    const lib = readFileSync(join(root, "src-tauri/src/lib.rs"), "utf8");
    expect(lib).toContain("network_commands::open_external");
    const link = readFileSync(join(root, "src/lib/components/dict/ExtLink.svelte"), "utf8");
    expect(link).toContain('invoke("open_external"');
    expect(link).not.toContain("plugin-opener");
    // The decision itself is tested in Rust (net::open::tests::ac_027_41_*), on the real function.
    const rs = readFileSync(join(root, "src-tauri/src/net/open.rs"), "utf8");
    expect(rs).toContain("ac_027_41_glob_tricks_and_other_urls_do_not");
  });

  it("AC-027-41: no UI code imports the opener plugin", () => {
    const bad = walk(join(root, "src"))
      .filter((p) => /\.(svelte|ts)$/.test(p) && !p.endsWith(".test.ts"))
      .filter((p) => readFileSync(p, "utf8").includes("plugin-opener"))
      .map((p) => relative(root, p));
    expect(bad).toEqual([]);
  });
});

describe("SPEC-027 no raw HTML", () => {
  it("AC-027-43: no raw-HTML tag in any .svelte file outside src/lib/icons/", () => {
    const needle = "{@" + "html";
    const offenders = walk(join(root, "src"))
      .filter((p) => p.endsWith(".svelte"))
      .filter((p) => !relative(join(root, "src"), p).startsWith(join("lib", "icons")))
      .filter((p) => readFileSync(p, "utf8").includes(needle))
      .map((p) => relative(root, p));
    expect(offenders).toEqual([]);
  });
});

describe("SPEC-027 built frontend", () => {
  const build = join(root, "build");
  const have = existsSync(build);

  it.skipIf(!have)("AC-027-39: no built file loads anything from outside", () => {
    const bad = [
      '<script src="http',
      "<script src='http",
      '<link href="http',
      '<img src="http',
      "<iframe",
      "url(http",
      '@import "http',
      'fetch("http',
      "new WebSocket(",
    ];
    const hits = [];
    for (const p of walk(build)) {
      if (!/\.(html|css|js|mjs)$/.test(p)) continue;
      const text = readFileSync(p, "utf8");
      for (const b of bad) if (text.includes(b)) hits.push(`${relative(root, p)}: ${b}`);
    }
    expect(hits).toEqual([]);
  });
});

describe("SPEC-027 allow-list at build time", () => {
  it("AC-027-34: the build variables cannot widen the allow-list (SPEC-056: no host variable is left)", () => {
    expect(checkBuildEnv({})).toEqual([]);
    for (const name of RETIRED.env)
      expect(checkBuildEnv({ [name]: "https://api.example.com" }).join(), name).toContain(name);
  });
  it("AC-027-34: the bundle must not contain the sandbox probe", () => {
    const files = ["flashtrans-ai", "llama-server", "LICENSE-llama.cpp"];
    expect(checkContents("linux", files)).toEqual([]);
    expect(checkContents("linux", [...files, "sandbox-probe"]).join()).toContain("sandbox-probe");
    expect(
      checkContents("windows", [
        "flashtrans-ai.exe",
        "llama-server.exe",
        "LICENSE-llama.cpp",
        "sandbox-probe.exe",
      ]).join(),
    ).toContain("sandbox-probe");
  });
});
