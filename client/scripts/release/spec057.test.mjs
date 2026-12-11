// SPEC-057: gói Microsoft Store (MSIX) — manifest, ánh xạ phiên bản, nội dung gói, luật kiểm, WACK, workflow (tĩnh).
import {
  chmodSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  symlinkSync,
  truncateSync,
  writeFileSync,
} from "node:fs";
import { VCRT_NOTICE, VCRT_REQUIRED } from "./vcrt.mjs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { describe, expect, it } from "vitest";
import { repoRoot } from "./common.mjs";
import {
  ASSETS,
  TEMPLATE_PATH,
  checkAssets,
  checkIdentity,
  compareTrees,
  findMakeAppx,
  hashTree,
  loadIdentity,
  manifestAssetPaths,
  renderManifest,
  stage,
  toMsixVersion,
} from "./make-msix.mjs";
import { MSIX_MAX_BYTES, checkContents, checkSizes } from "./inspect-bundle.mjs";
import { msixPlan, storeCheckName, storePackageName } from "./naming.mjs";
import { checkGathered } from "./gather-release.mjs";
import { parseWackReport, wackVerdict } from "./wack.mjs";
import { findAll, parseXml } from "./xml-lite.mjs";
import { runChecks } from "./release-check.mjs";
import { buildTinyGguf } from "../../tests/fixtures/make-tiny-gguf.mjs";

const identity = loadIdentity(repoRoot);
const template = readFileSync(join(repoRoot, TEMPLATE_PATH), "utf8");
const manifest = (v = "1.3.0") => renderManifest(identity, v, template);
const root = (v = "1.3.0") => parseXml(manifest(v));
const WF = readFileSync(join(import.meta.dirname, "public-workflows", "release.yml"), "utf8");
const PS = readFileSync(join(import.meta.dirname, "msix-smoke.ps1"), "utf8");
const POST = readFileSync(join(import.meta.dirname, "post-build.sh"), "utf8");
const tmp = () => mkdtempSync(join(tmpdir(), "spec057-"));

/** PNG tối thiểu: chữ ký + IHDR (đủ cho `readPngSize`). */
function png(w, h) {
  const b = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(b, 0);
  b.writeUInt32BE(13, 8);
  b.write("IHDR", 12, "latin1");
  b.writeUInt32BE(w, 16);
  b.writeUInt32BE(h, 20);
  return b;
}

/** Tách `jobs:` thành { tên: văn bản } (YAML 2 khoảng trắng). */
function jobsOf(text) {
  const body = text.slice(text.indexOf("\njobs:\n") + 6);
  const out = {};
  let cur = null;
  for (const line of body.split("\n")) {
    const m = line.match(/^ {2}([a-z][a-z-]*):\s*$/);
    if (m) {
      cur = m[1];
      out[cur] = "";
    } else if (cur) out[cur] += line + "\n";
  }
  return out;
}
/** Tách các bước (`      - ...`) của một job. */
const stepsOf = (job) => job.replace(/^ {6}#.*\n/gm, "").split(/\n(?= {6}- )/);
const msixSteps = (job) => stepsOf(job).filter((s) => /MSIX|msix|SPEC-057|dist-store/.test(s));

describe("SPEC-057 §4.1 manifest và gói", () => {
  it("AC-057-01: manifest mang đúng định danh, phiên bản X.Y.Z.0, x64, tên và logo", () => {
    const pkg = root();
    const id = findAll(pkg, "Identity")[0].attrs;
    expect(id.Name).toBe(identity.name);
    expect(id.Publisher).toBe(identity.publisher);
    expect(id.Version).toBe("1.3.0.0");
    expect(id.ProcessorArchitecture).toBe("x64");
    expect(findAll(pkg, "DisplayName")[0].text).toBe(identity.displayName);
    expect(findAll(pkg, "PublisherDisplayName")[0].text).toBe("Nihs Labs");
    expect(findAll(pkg, "Logo")[0].text).toBe("Assets\\StoreLogo.png");
    // Giá trị Store đã giữ (spec §1) nằm đúng trong identity.json — mọi nơi khác đọc từ đó.
    expect(identity).toEqual({
      name: "NihsLabs.FlashTransAI",
      publisher: "CN=4433A55E-EF99-4F10-AC8C-56207823B404",
      publisherDisplayName: "Nihs Labs",
      displayName: "FlashTransAI",
    });
  });

  it("AC-057-02: một Application full-trust, capability đúng tập, Windows.Desktop 10.0.19041.0", () => {
    const pkg = root();
    const apps = findAll(pkg, "Application");
    expect(apps).toHaveLength(1);
    expect(apps[0].attrs.Executable).toBe("flashtrans-ai.exe");
    expect(apps[0].attrs.EntryPoint).toBe("Windows.FullTrustApplication");
    const caps = findAll(pkg, "Capabilities")[0].children.map((c) => `${c.name}:${c.attrs.Name}`);
    expect(caps).toEqual(["rescap:Capability:runFullTrust", "rescap:Capability:allowElevation"]);
    expect(manifest()).not.toMatch(/internetClient|DeviceCapability|<Capability /);
    const dev = findAll(pkg, "TargetDeviceFamily");
    expect(dev).toHaveLength(1);
    expect(dev[0].attrs.Name).toBe("Windows.Desktop");
    expect(dev[0].attrs.MinVersion).toBe("10.0.19041.0");
    const v = (s) => s.split(".").map(Number);
    const [min, max] = [v(dev[0].attrs.MinVersion), v(dev[0].attrs.MaxVersionTested)];
    expect(
      max.findIndex((n, i) => n !== min[i]) === -1 ||
        max[max.findIndex((n, i) => n !== min[i])] > min[max.findIndex((n, i) => n !== min[i])],
    ).toBe(true);
  });

  it("AC-057-03: toMsixVersion ánh xạ X.Y.Z → X.Y.Z.0 và từ chối giá trị sai", () => {
    expect(toMsixVersion("0.1.0")).toBe("0.1.0.0");
    expect(toMsixVersion("1.2.3")).toBe("1.2.3.0");
    expect(toMsixVersion("65535.0.1")).toBe("65535.0.1.0");
    expect(() => toMsixVersion("1.2.3-rc.1")).toThrow(/pre-release không lên Store/);
    expect(() => toMsixVersion("1.2.3+build.5")).toThrow(/1\.2\.3\+build\.5/);
    expect(() => toMsixVersion("65536.0.0")).toThrow(/65536\.0\.0/);
    expect(() => toMsixVersion("1.2")).toThrow(/1\.2/);
  });

  it("AC-057-04: ảnh manifest tham chiếu phải có, là PNG và đúng kích thước", () => {
    const files = {
      "Assets/StoreLogo.png": png(50, 50),
      "Assets/Square44x44Logo.png": png(44, 44),
      "Assets/Square150x150Logo.png": png(150, 150),
    };
    const read = (rel) => files[rel] ?? null;
    expect(manifestAssetPaths(manifest()).sort()).toEqual(Object.keys(files).sort());
    expect(checkAssets(manifest(), read)).toEqual([]);
    const wrong = { ...files, "Assets/StoreLogo.png": png(51, 50) };
    expect(checkAssets(manifest(), (r) => wrong[r] ?? null).join()).toMatch(
      /StoreLogo\.png: 51×50, cần 50×50/,
    );
    const missing = { ...files };
    delete missing["Assets/Square44x44Logo.png"];
    expect(checkAssets(manifest(), (r) => missing[r] ?? null).join()).toMatch(
      /Square44x44Logo\.png.*không có/,
    );
    expect(checkAssets(manifest(), () => Buffer.from("not a png")).join()).toMatch(/không phải PNG/);
    // Ảnh thật của app (src-tauri/icons) đạt đúng các kích thước đó, không sinh lại.
    const icons = join(repoRoot, "src-tauri", "icons");
    const real = (rel) => {
      const p = join(icons, rel.split("/").pop());
      return existsSync(p) ? readFileSync(p) : null;
    };
    expect(Object.keys(ASSETS).every((n) => existsSync(join(icons, n)))).toBe(true);
    expect(checkAssets(manifest(), real)).toEqual([]);
  });

  it("AC-057-05: gói có đúng nội dung cây NSIS (sha256) trừ bộ gỡ; lệch → nêu tệp", () => {
    const nsis = tmp();
    for (const [p, c] of Object.entries({
      "flashtrans-ai.exe": "app",
      "llama-server.exe": "llama",
      "LICENSE-llama.cpp": "mit",
      "uninstall.exe": "nsis-uninstaller",
      "resources/model-catalog.json": "{}",
    })) {
      mkdirSync(join(nsis, p, ".."), { recursive: true });
      writeFileSync(join(nsis, p), c);
    }
    const staged = join(tmp(), "stage");
    stage({
      nsisDir: nsis,
      stageDir: staged,
      iconsDir: join(repoRoot, "src-tauri", "icons"),
      manifestXml: manifest(),
    });
    const msix = hashTree(staged);
    expect(Object.keys(msix)).not.toContain("uninstall.exe");
    expect(Object.keys(msix)).toContain("AppxManifest.xml");
    expect(Object.keys(msix).filter((r) => r.startsWith("Assets/")).length).toBe(3);
    expect(compareTrees(hashTree(nsis), msix)).toEqual([]);
    // Một byte khác → nêu tệp.
    writeFileSync(join(staged, "llama-server.exe"), "other");
    expect(compareTrees(hashTree(nsis), hashTree(staged)).join()).toMatch(/llama-server\.exe: sha256 khác/);
    // Thiếu tệp / tệp thừa / bộ gỡ lọt vào gói.
    const m2 = hashTree(staged);
    delete m2["LICENSE-llama.cpp"];
    m2["extra.dll"] = "x";
    m2["uninstall.exe"] = "x";
    const probs = compareTrees(hashTree(nsis), m2).join("\n");
    expect(probs).toMatch(/LICENSE-llama\.cpp.*thiếu/);
    expect(probs).toMatch(/extra\.dll.*thừa/);
    expect(probs).toMatch(/uninstall\.exe.*bộ gỡ/);
    // Bản sao đã ký thử có thêm chữ ký: không phải lỗi.
    const signed = { ...msix, "AppxSignature.p7x": "s" };
    expect(compareTrees(hashTree(nsis), signed)).toEqual([]);
  });

  it("AC-057-06: cây giải nén của .msix chịu đúng các luật của chế độ windows", () => {
    const ok = [
      "flashtrans-ai.exe",
      "llama-server.exe",
      "LICENSE-llama.cpp",
      ...VCRT_REQUIRED,
      VCRT_NOTICE,
      "AppxManifest.xml",
      "AppxBlockMap.xml",
      "[Content_Types].xml",
      "Assets/StoreLogo.png",
    ];
    expect(checkContents("windows-msix", ok)).toEqual([]);
    expect(checkContents("windows-msix", [...ok, "models/m.gguf"]).join()).toMatch(/model/);
    expect(checkContents("windows-msix", [...ok, "x/m.onnx", "a.pdb"]).length).toBe(2);
    expect(
      checkContents(
        "windows-msix",
        ok.filter((f) => f !== "llama-server.exe"),
      ).join(),
    ).toMatch(/thiếu llama-server\.exe/);
    expect(
      checkContents(
        "windows-msix",
        ok.filter((f) => f !== "LICENSE-llama.cpp"),
      ).join(),
    ).toMatch(/LICENSE-llama\.cpp/);
    expect(checkContents("windows-msix", [...ok, "sandbox-probe.exe"]).join()).toMatch(/sandbox-probe/);
    // Chạy thật qua CLI: cây hợp lệ thì thoát 0, có .gguf thì thoát ≠ 0.
    const dir = tmp();
    for (const f of ok) {
      mkdirSync(join(dir, f, ".."), { recursive: true });
      writeFileSync(join(dir, f), "x");
    }
    const run = () =>
      spawnSync(
        process.execPath,
        [join(repoRoot, "scripts/release/inspect-bundle.mjs"), "windows-msix", dir],
        {
          cwd: repoRoot,
          encoding: "utf8",
        },
      );
    expect(run().status).toBe(0);
    writeFileSync(join(dir, "m.gguf"), "x");
    const bad = run();
    expect(bad.status).not.toBe(0);
    expect(bad.stderr).toMatch(/m\.gguf/);
  });

  it("AC-057-07: .msix vượt 50 MiB → thoát ≠ 0 và in kích thước thực", () => {
    expect(MSIX_MAX_BYTES).toBe(52_428_800);
    expect(checkSizes({ "a.msix": MSIX_MAX_BYTES }).problems).toEqual([]);
    expect(checkSizes({ "a.msix": MSIX_MAX_BYTES + 1 }).problems.join()).toMatch(
      /52428801 byte vượt ngưỡng 52428800/,
    );
    const dir = tmp();
    for (const f of ["flashtrans-ai.exe", "llama-server.exe", "LICENSE-llama.cpp"])
      writeFileSync(join(dir, f), "x");
    const big = join(tmp(), "FlashTransAI_1.3.0_x64.msix");
    writeFileSync(big, "");
    truncateSync(big, MSIX_MAX_BYTES + 1);
    const r = spawnSync(
      process.execPath,
      [join(repoRoot, "scripts/release/inspect-bundle.mjs"), "windows-msix", dir, "--installer", big],
      {
        cwd: repoRoot,
        encoding: "utf8",
      },
    );
    expect(r.status).not.toBe(0);
    expect(r.stdout + r.stderr).toMatch(/52428801 byte/);
  });

  it.skipIf(process.platform === "win32")(
    "AC-057-08: makeappx pack; không thấy makeappx → thoát ≠ 0 nêu đường dẫn đã thử",
    () => {
      // Không có SDK: nêu các đường dẫn đã thử.
      const none = findMakeAppx({
        env: { "ProgramFiles(x86)": "C:\\PF86" },
        exists: () => false,
        list: () => ["10.0.19041.0", "10.0.22621.0", "x"],
      });
      expect(none.path).toBeUndefined();
      expect(none.tried[0]).toMatch(/10\.0\.22621\.0.*x64.*makeappx\.exe$/);
      // Có SDK: lấy bản mới nhất.
      const found = findMakeAppx({
        env: { "ProgramFiles(x86)": "C:\\PF86" },
        exists: (p) => p.includes("22621"),
        list: () => ["10.0.19041.0", "10.0.22621.0"],
      });
      expect(found.path).toMatch(/22621/);
      // CLI: makeappx giả trên PATH tạo tệp ra.
      const nsis = tmp();
      for (const f of ["flashtrans-ai.exe", "llama-server.exe", "LICENSE-llama.cpp"])
        writeFileSync(join(nsis, f), "x");
      const bin = tmp();
      writeFileSync(
        join(bin, "makeappx"),
        '#!/bin/sh\n[ "$1" = pack ] && [ "$2" = /o ] && [ "$3" = /d ] && [ -f "$4/AppxManifest.xml" ] && echo msix > "$6"\n',
      );
      chmodSync(join(bin, "makeappx"), 0o755);
      const out = join(tmp(), "o.msix");
      const run = (path) =>
        spawnSync(
          process.execPath,
          [
            join(repoRoot, "scripts/release/make-msix.mjs"),
            "--version",
            "1.3.0",
            "--nsis-dir",
            nsis,
            "--out",
            out,
          ],
          {
            cwd: repoRoot,
            env: { PATH: path },
            encoding: "utf8",
          },
        );
      const ok = run(bin);
      expect(ok.status, ok.stderr).toBe(0);
      expect(existsSync(out)).toBe(true);
      const bad = run(tmp());
      expect(bad.status).not.toBe(0);
      expect(bad.stderr).toMatch(/không tìm thấy makeappx\.exe/);
    },
  );

  it("AC-057-09: định danh Store bị sửa nhầm → release:check đỏ và nêu trường", () => {
    expect(checkIdentity(identity)).toEqual([]);
    expect(checkIdentity({ ...identity, name: "Other.App" }).join()).toMatch(/name/);
    expect(checkIdentity({ ...identity, publisher: "CN=nope" }).join()).toMatch(/publisher/);
    expect(
      checkIdentity({ ...identity, publisher: "CN=4433a55e-ef99-4f10-ac8c-56207823b404" }).join(),
    ).toMatch(/publisher/);
    // `pnpm release:check` trên một bản sao có identity.json sai.
    const fake = tmp();
    for (const n of readdirSync(repoRoot)) {
      if (["node_modules", "target", "build", ".svelte-kit", "dist", "dist-store"].includes(n)) continue;
      if (n === "src-tauri") continue;
      symlinkSync(join(repoRoot, n), join(fake, n));
    }
    mkdirSync(join(fake, "src-tauri"));
    for (const n of readdirSync(join(repoRoot, "src-tauri"))) {
      if (n === "target" || n === "windows") continue;
      symlinkSync(join(repoRoot, "src-tauri", n), join(fake, "src-tauri", n));
    }
    cpSync(join(repoRoot, "src-tauri", "windows"), join(fake, "src-tauri", "windows"), { recursive: true });
    expect(runChecks(fake, { env: {} }).problems.filter((p) => p.startsWith("[store]"))).toEqual([]);
    writeFileSync(
      join(fake, "src-tauri/windows/store/identity.json"),
      JSON.stringify({ ...identity, name: "Typo.FlashTransAI" }),
    );
    const bad = runChecks(fake, { env: {} }).problems.filter((p) => p.startsWith("[store]"));
    expect(bad.join()).toMatch(/name/);
    writeFileSync(
      join(fake, "src-tauri/windows/store/identity.json"),
      JSON.stringify({ ...identity, publisher: "CN=not-a-guid" }),
    );
    const badPub = runChecks(fake, { env: {} }).problems.filter((p) => p.startsWith("[store]"));
    expect(badPub.join()).toMatch(/publisher/);
  });

  it("AC-057-32: Resources đúng en-us, vi-vn, ja-jp theo thứ tự", () => {
    const langs = findAll(root(), "Resource").map((r) => r.attrs.Language);
    expect(langs).toEqual(["en-us", "vi-vn", "ja-jp"]);
  });

  it("AC-057-23: fixture GGUF là tệp siêu dữ liệu nhỏ, sinh bằng script (không model bên thứ ba)", () => {
    const f = join(repoRoot, "tests/fixtures/tiny-vocab.gguf");
    const bytes = readFileSync(f);
    expect(bytes.equals(buildTinyGguf())).toBe(true);
    expect(bytes.length).toBeLessThanOrEqual(10 * 1024 * 1024);
    expect(bytes.toString("latin1", 0, 4)).toBe("GGUF");
    expect(bytes.readUInt32LE(4)).toBe(3); // version
    expect(bytes.readBigUInt64LE(8)).toBe(0n); // tensors
  });
});

describe("SPEC-057 §4.3 kiểm trên runner Windows (tĩnh: workflow + script)", () => {
  const jobs = jobsOf(WF);

  it("AC-057-19: chứng chỉ thử sinh trong job, subject = publisher, EKU Code Signing, ≤ 1 ngày, chỉ ký BẢN SAO, xoá cuối job", () => {
    expect(PS).toContain("New-SelfSignedCertificate");
    expect(PS).toMatch(/-Subject \$ident\.publisher/);
    expect(PS).toContain("1.3.6.1.5.5.7.3.3");
    const hours = Number(PS.match(/-NotAfter \(Get-Date\)\.AddHours\((\d+)\)/)?.[1]);
    expect(hours).toBeGreaterThan(0);
    expect(hours).toBeLessThanOrEqual(24);
    expect(PS).toMatch(/Copy-Item -Force \$Msix \$testSigned/);
    expect(PS).toMatch(/testsigned\.msix/);
    expect(PS).toMatch(/Cert:\\LocalMachine\\TrustedPeople/);
    // .pfx và bản sao đã ký nằm ngoài dist-store; không artifact nào khớp.
    for (const job of [jobs["dry-run"], jobs.build]) {
      const uploads = stepsOf(job).filter((s) => s.includes("upload-artifact"));
      for (const u of uploads) expect(u).not.toMatch(/\.pfx|testsigned|msix-test|RUNNER_TEMP/);
      const cleanup = stepsOf(job).find((s) => /AC-057-19 remove the MSIX test certificate/.test(s));
      expect(cleanup).toMatch(/if: always\(\)/);
      expect(cleanup).toMatch(/Remove-Item/);
      expect(cleanup).toMatch(/msix-test/);
    }
    expect(PS).toMatch(/finally \{[\s\S]*Remove-Item[\s\S]*test-signing|finally \{[\s\S]*\$pfx/);
    // Chứng chỉ thử không bao giờ ở trong cây phát hành.
    expect(POST).not.toMatch(/cp .*testsigned/);
  });

  it("AC-057-20: Add-AppxPackage bản sao đã ký, kiểm Name / Publisher / Version", () => {
    expect(PS).toMatch(/Add-AppxPackage -Path \$testSigned/);
    expect(PS).toMatch(/Get-AppxPackage -Name \$ident\.name/);
    expect(PS).toMatch(/\$pkg\.Publisher -ne \$ident\.publisher/);
    expect(PS).toMatch(/\$pkg\.PackageFullName -notlike "\*_\$\(\$MsixVersion\)_\*"/);
    expect(PS).toMatch(/Import-Module Appx -UseWindowsPowerShell/);
  });

  it("AC-057-21: --self-check trong ngữ cảnh gói, dòng 2 distribution=store, ≤ 30 s", () => {
    expect(PS).toMatch(/--self-check `"\$sc`"/);
    expect(PS).toMatch(/Invoke-InPackage \$aumid .*\$sc 30/);
    expect(PS).toContain("distribution=store");
    expect(PS).toContain("IApplicationActivationManager");
  });

  it("AC-057-22: cấp loopback cho profile thử từ app đóng gói (allowElevation)", () => {
    expect(PS).toContain("--grant-sidecar-loopback --profile $sbProfile");
    expect(PS).toContain("FlashTransAI.Sidecar.Test");
    expect(PS).toMatch(/loopback_exempt=true/);
    expect(PS).toMatch(/SetEnvironmentVariable\('CI', 'true', 'User'\)/);
    expect(PS).toMatch(/SetEnvironmentVariable\('CI', \$null, 'User'\)/);
  });

  it("AC-057-23: sidecar đọc model trong sandbox, đòi sandbox=windows_appcontainer và model_read=true", () => {
    expect(PS).toContain("--self-check sidecar");
    expect(PS).toMatch(/sandbox=windows_appcontainer/);
    expect(PS).toMatch(/model_read=true/);
    expect(POST).toContain("tests/fixtures/tiny-vocab.gguf");
  });

  it("AC-057-24: llama-server --version từ InstallLocation trong ≤ 10 s", () => {
    // WindowsApps files only start inside the package context: the packaged app runs it.
    expect(PS).toMatch(/Invoke-InPackage \$aumid "--self-check llama-version/);
    expect(PS).toMatch(/\^exit=0\$/);
    expect(PS).toMatch(/\$ms -gt 10000/);
  });

  it("AC-057-25: Remove-AppxPackage và gói không còn", () => {
    expect(PS).toMatch(/Remove-AppxPackage -Package \$pkg\.PackageFullName/);
    expect(PS).toMatch(/if \(Get-AppxPackage -Name \$ident\.name\) \{ Fail/);
  });

  it("AC-057-26: WACK PASS / WARNING xanh, FAIL đỏ kèm tên test, không có appcert.exe thì chỉ ghi skipped", () => {
    const report = (overall, tests) =>
      `<?xml version="1.0" encoding="UTF-16"?><REPORT OVERALL_RESULT="${overall}"><REQUIREMENTS>` +
      tests
        .map(
          ([n, r]) =>
            `<REQUIREMENT NUMBER="1" TITLE="Installation tests"><TEST INDEX="1" NAME="${n}"><RESULT><![CDATA[${r}]]></RESULT></TEST></REQUIREMENT>`,
        )
        .join("") +
      "</REQUIREMENTS></REPORT>";
    const pass = wackVerdict(report("PASS", [["App manifest", "PASS"]]));
    expect(pass.status).toBe("pass");
    expect(wackVerdict(report("WARNING", [["Branding", "WARNING"]])).status).toBe("pass");
    const fail = wackVerdict(
      report("FAIL", [
        ["App manifest", "PASS"],
        ["Supported APIs", "FAIL"],
      ]),
    );
    expect(fail.status).toBe("fail");
    expect(fail.lines.join("\n")).toMatch(/Supported APIs/);
    expect(fail.lines.join("\n")).not.toMatch(/App manifest/);
    expect(parseWackReport(report("PASS", []))).toEqual({ overall: "PASS", failed: [] });
    // Báo cáo UTF-16 LE của appcert.exe.
    const utf16 = Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(report("PASS", []), "utf16le")]);
    expect(wackVerdict(utf16).status).toBe("pass");
    // Không có appcert.exe: không đỏ, job summary ghi dòng cố định.
    const skipped = wackVerdict(null);
    expect(skipped.status).toBe("skipped");
    expect(skipped.lines[0]).toBe("WACK skipped: appcert.exe not found");
    expect(wackVerdict("<garbage").status).toBe("fail");
    expect(PS).toMatch(/appcert\.exe/);
    expect(PS).toMatch(/-reportoutputpath \$report/);
  });

  it("AC-057-27: dry-run không environment / secret, artifact gói kiểm -dryrun, các bước MSIX không dùng secrets.*", () => {
    const dry = jobs["dry-run"];
    expect(dry).not.toMatch(/^ {4}environment:/m);
    const steps = msixSteps(dry);
    expect(steps.length).toBeGreaterThanOrEqual(3);
    for (const s of steps) expect(s).not.toMatch(/secrets\./);
    expect(dry).toMatch(/MSIX_DRY_RUN: "1"/);
    expect(dry).toMatch(/msix-plan\.mjs "\$VERSION" --dry-run/);
    expect(dry).toMatch(/name: \$\{\{ steps\.msix\.outputs\.artifact \}\}/);
    expect(dry).toMatch(/path: client\/dist-store/);
    // Tên theo kế hoạch: đúng artifact và hậu tố -dryrun.
    const rc = msixPlan({ version: "1.3.0-rc.1", dryRun: true });
    expect(rc.artifact).toBe("store-msix-check-1.3.0-rc.1-dryrun");
    expect(rc.file).toBe("FlashTransAI_1.3.0-rc.1_x64-storecheck-dryrun.msix");
    expect(rc.upload).toBe(true);
    const stable = msixPlan({ version: "1.3.0", dryRun: true });
    expect(stable.file).toBe("FlashTransAI_1.3.0_x64-dryrun.msix");
    expect(stable.artifact).toBe("store-msix-check-1.3.0-dryrun");
    // NFR-057-03: không secret mới trong cả script kiểm.
    expect(PS).not.toMatch(/secrets\./);
  });

  it("AC-057-28: tag pre-release không có gói Store, chỉ gói kiểm storecheck và không upload", () => {
    expect(() => storePackageName("1.3.0-rc.1")).toThrow(/pre-release/);
    expect(storeCheckName("1.3.0-rc.1")).toBe("FlashTransAI_1.3.0-rc.1_x64-storecheck.msix");
    const p = msixPlan({ version: "1.3.0-rc.1" });
    expect(p).toMatchObject({
      kind: "check",
      msixVersion: "1.3.0.0",
      file: "FlashTransAI_1.3.0-rc.1_x64-storecheck.msix",
      artifact: null,
      upload: false,
    });
    expect(p.summary).toBe("pre-release: không có gói Store");
    // Workflow: upload chỉ khi plan.upload == 'true'; bước post-build dùng `--check` cho pre-release.
    expect(jobs.build).toMatch(/if: matrix\.rt == 'windows' && steps\.msix\.outputs\.upload == 'true'/);
    expect(POST).toMatch(/case "\$VERSION" in \*-\*\) check="--check"/);
  });

  it("AC-057-29: tag chính thức → artifact store-msix-<v> 90 ngày, không vào release, gather từ chối .msix", () => {
    const p = msixPlan({ version: "1.3.0" });
    expect(p).toMatchObject({
      kind: "store",
      file: "FlashTransAI_1.3.0_x64.msix",
      artifact: "store-msix-1.3.0",
      upload: true,
      retentionDays: 90,
    });
    expect(storePackageName("1.3.0")).toBe("FlashTransAI_1.3.0_x64.msix");
    expect(jobs.build).toMatch(/name: \$\{\{ steps\.msix\.outputs\.artifact \}\}/);
    expect(jobs.build).toMatch(/retention-days: \$\{\{ steps\.msix\.outputs\.retention_days \}\}/);
    // Artifact của gói Store không khớp mẫu `release-*` mà job release tải về.
    expect(jobs.release).toMatch(/pattern: release-\*/);
    // gather-release từ chối .msix lạ (tập AC-056-45 không đổi).
    const base = ["macos-aarch64", "windows-x86_64", "linux-x86_64"];
    void base;
    const names = [
      "FlashTransAI_1.3.0_x64-setup.exe",
      "FlashTransAI_1.3.0_x64.msix",
      "FlashTransAI_1.3.0_x64.msix.sha256",
    ];
    const probs = checkGathered("1.3.0", names, { platforms: ["windows-x86_64"], updater: false }).join("\n");
    expect(probs).toMatch(/FlashTransAI_1\.3\.0_x64\.msix \(gói Store chỉ nằm ở artifact/);
    expect(probs).toMatch(/\.msix\.sha256/);
    expect(
      checkGathered("1.3.0", names.slice(0, 1), { platforms: ["windows-x86_64"], updater: false }),
    ).toEqual([]);
  });

  it("NFR-057-01: job Windows còn chỗ cho phần kiểm MSIX (timeout 90 phút)", () => {
    expect(jobs.build).toMatch(/timeout-minutes: 90/);
    expect(jobs["dry-run"]).toMatch(/timeout-minutes: 90/);
  });

  it("AC-057-08: post-build.sh đóng gói từ cây NSIS đã cài rồi chạy kiểm trên runner", () => {
    expect(POST).toMatch(/msix_build_and_check "\$UNPACK\/app"/);
    expect(POST).toMatch(/make-msix\.mjs" --version "\$VERSION" \$check --nsis-dir "\$app"/);
    expect(POST).toMatch(/inspect-bundle\.mjs" windows-msix "\$UNPACK\/msix-stage"/);
    expect(POST).toMatch(/msix-smoke\.ps1/);
    // Giữ nguyên các kiểm của SPEC-056 (sandbox test dùng bản release) trước phần MSIX.
    expect(POST.indexOf('sandbox_smoke "$UNPACK/app/llama-server.exe"')).toBeLessThan(
      POST.indexOf('msix_build_and_check "$UNPACK/app"'),
    );
  });
});
