// SPEC-022 §4.2 — nội dung gói, phụ thuộc động, kích thước.
import { describe, expect, it } from "vitest";
import { buildSidecarConfig } from "../../scripts/sidecar-config.mjs";
import { VCRT_NOTICE, VCRT_REQUIRED, findCrtDir, pickVcrtDlls } from "./vcrt.mjs";
import {
  MAX_INSTALLER_BYTES,
  MAX_WIN_LINUX_BYTES,
  MAX_APPIMAGE_BYTES,
  checkContents,
  checkDeps,
  checkSizes,
  parseOtool,
  parsePeImports,
  parseReadelf,
} from "./inspect-bundle.mjs";

const MAC_OK = [
  "Contents/MacOS/flashtrans-ai",
  "Contents/MacOS/llama-server",
  "Contents/MacOS/libllama.dylib",
  "Contents/Resources/LICENSE-llama.cpp",
  "Contents/Resources/icon.icns",
];

describe("AC-022-09 sidecar next to the main executable", () => {
  it("AC-022-09: complete macOS / Linux / Windows packages pass", () => {
    expect(checkContents("macos", MAC_OK)).toEqual([]);
    expect(
      checkContents("linux", [
        "usr/bin/flashtrans-ai",
        "usr/bin/llama-server",
        "usr/lib/FlashTransAI/LICENSE-llama.cpp",
      ]),
    ).toEqual([]);
    expect(
      checkContents("windows", [
        "flashtrans-ai.exe",
        "llama-server.exe",
        "LICENSE-llama.cpp",
        ...VCRT_REQUIRED,
        VCRT_NOTICE,
      ]),
    ).toEqual([]);
  });
  it("AC-022-09: missing sidecar, sidecar in another folder, missing license fail", () => {
    expect(
      checkContents(
        "macos",
        MAC_OK.filter((f) => !f.endsWith("llama-server")),
      ).join(),
    ).toContain("thiếu llama-server");
    expect(
      checkContents("macos", [
        ...MAC_OK.filter((f) => !f.endsWith("llama-server")),
        "Contents/Resources/llama-server",
      ]).join(),
    ).toContain("cùng thư mục");
    expect(
      checkContents(
        "macos",
        MAC_OK.filter((f) => !f.includes("LICENSE")),
      ).join(),
    ).toContain("LICENSE-llama.cpp");
    expect(checkContents("windows", ["flashtrans-ai.exe", "LICENSE-llama.cpp"]).join()).toContain(
      "llama-server.exe",
    );
  });
  it("AC-022-09: the sidecar config places libraries beside llama-server on every OS", () => {
    const mac = buildSidecarConfig("macos", ["libllama.dylib", "libggml.dylib"]).bundle;
    expect(mac.externalBin).toEqual(["binaries/llama/llama-server"]);
    expect(Object.keys(mac.macOS.files)).toEqual(["MacOS/libggml.dylib", "MacOS/libllama.dylib"]);
    expect(Object.keys(buildSidecarConfig("linux", ["libllama.so"]).bundle.linux.deb.files)).toEqual([
      "/usr/bin/libllama.so",
    ]);
    expect(buildSidecarConfig("windows", ["ggml.dll"]).bundle.resources["binaries/llama/ggml.dll"]).toBe(
      "ggml.dll",
    );
    expect(() => buildSidecarConfig("beos", [])).toThrow();
  });
});

describe("AC-022-10 dynamic dependencies", () => {
  const OTOOL = `Contents/MacOS/llama-server:
\t@rpath/libllama.dylib (compatibility version 0.0.0, current version 0.0.0)
\t/usr/lib/libc++.1.dylib (compatibility version 1.0.0, current version 1900.0.0)
\t/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation (compatibility version 300.0.0, current version 3000.0.0)
`;
  const files = MAC_OK;
  it("AC-022-10: parses otool -L and readelf -d output", () => {
    expect(parseOtool(OTOOL)).toEqual([
      "@rpath/libllama.dylib",
      "/usr/lib/libc++.1.dylib",
      "/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation",
    ]);
    const r = parseReadelf(
      " 0x01 (NEEDED)  Shared library: [libllama.so]\n 0x02 (NEEDED)  Shared library: [libc.so.6]\n 0x1d (RUNPATH)  Library runpath: [$ORIGIN]\n",
    );
    expect(r).toEqual({ needed: ["libllama.so", "libc.so.6"], runpath: "$ORIGIN" });
  });
  it("AC-022-10: system libraries and libraries inside the bundle pass (macOS)", () => {
    expect(checkDeps("macos", [{ binary: "llama-server", libs: parseOtool(OTOOL) }], files)).toEqual([]);
  });
  it("AC-022-10: a missing bundled dylib, an outside path, a build-machine path fail", () => {
    const miss = checkDeps(
      "macos",
      [{ binary: "llama-server", libs: ["@rpath/libggml.dylib"] }],
      files,
    ).join();
    expect(miss).toContain("libggml.dylib");
    expect(
      checkDeps("macos", [{ binary: "x", libs: ["/opt/homebrew/lib/libz.dylib"] }], files).join(),
    ).toContain("ngoài gói");
    expect(
      checkDeps("macos", [{ binary: "x", libs: [`/${"Users"}/runner/work/lib/libz.dylib`] }], files).join(),
    ).toContain("máy build");
    expect(
      checkDeps(
        "linux",
        [{ binary: "x", libs: ["libfoo.so"], runpath: `/${"home"}/runner/lib` }],
        files,
      ).join(),
    ).toContain("rpath");
  });
  it("AC-022-10: Linux and Windows system lists and bundled libraries", () => {
    expect(
      checkDeps(
        "linux",
        [{ binary: "a", libs: ["libc.so.6", "libstdc++.so.6", "libwebkit2gtk-4.1.so.0", "libllama.so"] }],
        ["libllama.so"],
      ),
    ).toEqual([]);
    expect(checkDeps("linux", [{ binary: "a", libs: ["libonnxruntime.so.1"] }], []).join()).toContain(
      "libonnxruntime",
    );
    expect(
      checkDeps(
        "windows",
        [
          {
            binary: "a",
            libs: ["KERNEL32.dll", "api-ms-win-crt-runtime-l1-1-0.dll", "VCRUNTIME140.dll", "ggml.dll"],
          },
        ],
        ["ggml.dll", "vcruntime140.dll"],
      ),
    ).toEqual([]);
    expect(checkDeps("windows", [{ binary: "a", libs: ["libgomp-1.dll"] }], []).join()).toContain(
      "libgomp-1.dll",
    );
  });
  it("AC-022-10: reads the PE import table", () => {
    // Tối giản: MZ + PE header + 1 section chứa bảng import trỏ tới "kernel32.dll".
    const buf = Buffer.alloc(0x400);
    buf.write("MZ", 0, "latin1");
    buf.writeUInt32LE(0x80, 0x3c);
    buf.write("PE\0\0", 0x80, "latin1");
    buf.writeUInt16LE(1, 0x80 + 6); // 1 section
    buf.writeUInt16LE(0xf0, 0x80 + 20); // optional header size
    const opt = 0x80 + 24;
    buf.writeUInt16LE(0x20b, opt); // PE32+
    buf.writeUInt32LE(0x1000, opt + 112 + 8); // import dir RVA
    const sec = opt + 0xf0;
    buf.writeUInt32LE(0x200, sec + 8); // VirtualSize
    buf.writeUInt32LE(0x1000, sec + 12); // VA
    buf.writeUInt32LE(0x200, sec + 20); // raw ptr
    buf.writeUInt32LE(0x1040, 0x200 + 12); // import descriptor Name RVA
    buf.write("kernel32.dll\0", 0x240, "latin1");
    expect(parsePeImports(buf)).toEqual(["kernel32.dll"]);
    expect(parsePeImports(Buffer.from("nope"))).toEqual([]);
  });
});

describe("AC-022-11 no models or dictionary packs in the bundle", () => {
  it("AC-022-11: .gguf / .onnx / .safetensors / dictionary packs fail", () => {
    for (const bad of [
      "Resources/m.gguf",
      "Resources/ocr/det.onnx",
      "x/model.safetensors",
      "Resources/dictionary-ja-vi.tar.zst",
    ]) {
      expect(checkContents("macos", [...MAC_OK, bad]).join(), bad).toContain("model");
    }
  });
});

describe("AC-022-10 Linux system libraries of the screen-capture stack", () => {
  it("AC-022-10: libgbm, libxcb, libwayland-client and libdbus-1 count as system libraries (deb depends)", () => {
    const libs = ["libgbm.so.1", "libxcb.so.1", "libwayland-client.so.0", "libdbus-1.so.3"];
    expect(checkDeps("linux", [{ binary: "usr/bin/flashtrans-ai", libs }], [])).toEqual([]);
    expect(
      checkDeps("linux", [{ binary: "usr/bin/flashtrans-ai", libs: ["libfoo.so.1"] }], []).join(),
    ).toContain("libfoo");
  });
  it("AC-022-10: upper-case names (libX11, libGL, libEGL) and the AppImage excludelist count as system libraries", () => {
    const libs = [
      "libX11.so.6",
      "libX11-xcb.so.1",
      "libGL.so.1",
      "libEGL.so.1",
      "libdrm.so.2",
      "libexpat.so.1",
      "libfribidi.so.0",
      "libgmp.so.10",
      "libgpg-error.so.0",
      "libcom_err.so.2",
    ];
    expect(checkDeps("linux", [{ binary: "usr/lib/libgtk-3.so.0", libs }], [])).toEqual([]);
  });
});

describe("AC-022-10 Windows system DLLs of the app", () => {
  it("AC-022-10: bcryptprimitives, pdh, winhttp, d3d12 and DirectML count as Windows system DLLs", () => {
    const libs = ["bcryptprimitives.dll", "pdh.dll", "WINHTTP.dll", "d3d12.dll", "DirectML.dll"];
    expect(checkDeps("windows", [{ binary: "flashtrans-ai.exe", libs }], [])).toEqual([]);
  });
});

describe("AC-022-12 installer size", () => {
  it("AC-022-12: within the threshold passes and lists each size in bytes", () => {
    const r = checkSizes({ "a.dmg": 1000, "b.deb": MAX_INSTALLER_BYTES });
    expect(r.problems).toEqual([]);
    expect(r.lines).toContain("a.dmg: 1000 byte");
  });
  it("AC-022-12: over the threshold fails", () => {
    expect(checkSizes({ "big.dmg": MAX_INSTALLER_BYTES + 1 }).problems.join()).toContain("big.dmg");
    expect(checkSizes({ "big.AppImage": MAX_APPIMAGE_BYTES + 1 }).problems.join()).toContain("big.AppImage");
    expect(checkSizes({ "ok.AppImage": 117 * 1024 * 1024 }).problems).toEqual([]);
    expect(checkSizes({ "big.deb": MAX_WIN_LINUX_BYTES + 1 }).problems.join()).toContain("big.deb");
    expect(checkSizes({ "big-setup.exe": MAX_WIN_LINUX_BYTES + 1 }).problems.join()).toContain(
      "big-setup.exe",
    );
  });
  it("AC-022-12: Windows / Linux installers (llama.cpp CPU builds) use their own limit; macOS keeps 25 MiB", () => {
    expect(MAX_WIN_LINUX_BYTES).toBe(50 * 1024 * 1024);
    const r = checkSizes({
      "a.deb": MAX_INSTALLER_BYTES + 1,
      "b-setup.exe": MAX_WIN_LINUX_BYTES,
      "c.dmg": MAX_INSTALLER_BYTES + 1,
    });
    expect(r.problems.join()).toContain("c.dmg");
    expect(r.problems.join()).not.toContain("a.deb");
    expect(r.problems.join()).not.toContain("b-setup.exe");
  });
});

describe("AC-022-12 symlinked libraries are not triplicated", () => {
  it("AC-022-12: keeps only the SONAME-level name of a 3-name group (macOS and Linux layouts)", async () => {
    const { dedupeLibs } = await import("../../scripts/sidecar-config.mjs");
    expect(
      dedupeLibs([
        { name: "libllama.1.0.0.dylib", real: "/a" },
        { name: "libllama.1.dylib", real: "/a" },
        { name: "libllama.dylib", real: "/a" },
        { name: "libllama-server-impl.dylib", real: "/b" },
      ]),
    ).toEqual(["libllama-server-impl.dylib", "libllama.1.dylib"]);
    expect(
      dedupeLibs([
        { name: "libggml.so", real: "/c" },
        { name: "libggml.so.0", real: "/c" },
        { name: "libggml.so.0.9.5", real: "/c" },
      ]),
    ).toEqual(["libggml.so.0"]);
  });
});

describe("AC-022-72..75 VC++ runtime ships app-local on Windows", () => {
  const WIN = ["flashtrans-ai.exe", "llama-server.exe", "LICENSE-llama.cpp"];
  it("AC-022-74: a Windows package (NSIS, MSI, MSIX tree) without the VC++ runtime next to the exe fails", () => {
    for (const os of ["windows", "windows-msi", "windows-msix"]) {
      const msg = checkContents(os, WIN).join();
      expect(msg, os).toContain("msvcp140_1.dll");
      expect(msg, os).toContain("vcruntime140.dll");
      expect(checkContents(os, [...WIN, ...VCRT_REQUIRED, VCRT_NOTICE]), os).toEqual([]);
      // Q26: the third-party notice must ship too
      expect(checkContents(os, [...WIN, ...VCRT_REQUIRED]).join(), os).toContain(VCRT_NOTICE.toLowerCase());
    }
    // in another folder does not count
    expect(checkContents("windows", [...WIN, ...VCRT_REQUIRED.map((d) => `x/${d}`)]).join()).toContain(
      "VC++ runtime",
    );
    // macOS / Linux are not affected
    expect(checkContents("macos", MAC_OK)).toEqual([]);
  });
  it("AC-022-75: msvcp140* / vcruntime140* imports are no longer treated as Windows system DLLs", () => {
    const libs = ["MSVCP140.dll", "MSVCP140_1.dll", "VCRUNTIME140.dll", "api-ms-win-crt-runtime-l1-1-0.dll"];
    const miss = checkDeps("windows", [{ binary: "flashtrans-ai.exe", libs }], []).join();
    expect(miss).toContain("MSVCP140_1.dll");
    expect(miss).not.toContain("api-ms-win-crt");
    expect(checkDeps("windows", [{ binary: "flashtrans-ai.exe", libs }], [...VCRT_REQUIRED])).toEqual([]);
  });
  it("AC-022-73: sidecar config places the runtime DLLs next to the main executable", () => {
    const res = buildSidecarConfig("windows", ["ggml.dll"], ["vcruntime140.dll", "msvcp140_1.dll"]).bundle
      .resources;
    expect(res["binaries/vcrt/msvcp140_1.dll"]).toBe("msvcp140_1.dll");
    expect(res["binaries/vcrt/vcruntime140.dll"]).toBe("vcruntime140.dll");
    expect(res[`binaries/vcrt/${VCRT_NOTICE}`]).toBe(VCRT_NOTICE);
    expect(buildSidecarConfig("macos", [], ["msvcp140.dll"]).bundle.resources).toEqual({
      "binaries/llama/LICENSE-llama.cpp": "LICENSE-llama.cpp",
    });
  });
  it("AC-022-72: picks the runtime DLLs of a CRT folder and reports missing ones", () => {
    const all = [
      ...VCRT_REQUIRED.map((d) => d.toUpperCase()),
      "msvcp140_atomic_wait.dll",
      "concrt140.dll",
      "vccorlib140.dll",
    ];
    const r = pickVcrtDlls(all);
    expect(r.missing).toEqual([]);
    expect(r.dlls).toContain("msvcp140_atomic_wait.dll");
    expect(r.dlls).not.toContain("concrt140.dll");
    expect(pickVcrtDlls(["msvcp140.dll"]).missing).toContain("msvcp140_1.dll");
  });
  it("AC-022-72: finds the newest Microsoft.VC14x.CRT folder of the redistributable", () => {
    const tree = {
      R: ["14.38.33130", "14.40.33807", "v143"],
      "R/14.40.33807/x64": ["Microsoft.VC143.CRT", "Microsoft.VC143.OpenMP"],
      "R/14.38.33130/x64": ["Microsoft.VC143.CRT"],
    };
    const list = (d) => tree[d.split("\\").join("/")] ?? [];
    expect(findCrtDir("R", "x64", list).split("\\").join("/")).toBe("R/14.40.33807/x64/Microsoft.VC143.CRT");
    expect(findCrtDir("R", "arm64", list)).toBeNull();
  });
});
