#!/usr/bin/env node
// `pnpm eval` (SPEC-023): quality regression gate with real models, run on a
// dev machine (never in CI, never in `test:all`). A thin wrapper around the Rust
// runner `src-tauri/examples/quality_eval.rs`, which uses the app's own
// translate Engine. Arguments are passed through, e.g.
//   pnpm eval --model qwen3-1.7b-q4km --limit 5
// Exit code: 0 ok, 1 below threshold, 2 error / nothing measured, 130 cancelled.

import { spawn } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);

if (args.includes("--help") || args.includes("-h")) {
  console.log(`pnpm eval --only rewrite --backend <module.mjs> --model <id>...   (SPEC-041, tests/eval/rewrite)
pnpm eval [--only ocr|translate] [--model <id>]... [--set flores200|short]
          [--direction ja-vi] [--limit N] [--require <id>]... [--strict]
          [--timeout-s N] [--no-latest]
Models are read from FLASHTRANS_MODELS_DIR (default: the app's models folder).
Updates tests/eval/reports/latest.json on a complete run: commit it.`);
  process.exit(0);
}

// SPEC-041: `--only rewrite` scores "Gợi ý cách nói" with the Node runner (rules only, a backend
// module gives the model's raw answers); everything else goes to the Rust runner.
const only = args.indexOf("--only");
const rewriteOnly = only >= 0 && args[only + 1] === "rewrite";
const child = rewriteOnly
  ? spawn(
      process.execPath,
      [join(root, "scripts/rewrite-eval.mjs"), ...args.filter((_, i) => i !== only && i !== only + 1)],
      {
        cwd: root,
        stdio: "inherit",
      },
    )
  : spawn("cargo", ["run", "-q", "-p", "flashtrans-ai", "--example", "quality_eval", "--", ...args], {
      cwd: root,
      stdio: "inherit",
    });
// Ctrl+C reaches the whole foreground process group; the runner stops llama-server
// and exits 130 by itself. Do not die first.
process.on("SIGINT", () => {});
child.on("error", (e) => {
  console.error(`không chạy được cargo: ${e.message}`);
  process.exit(2);
});
child.on("exit", (code, signal) => process.exit(code ?? (signal === "SIGINT" ? 130 : 2)));
