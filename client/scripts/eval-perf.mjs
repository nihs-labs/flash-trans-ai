#!/usr/bin/env node
// `pnpm eval:perf` (SPEC-021 AC-021-05) and `pnpm eval:perf -- --explain <E> --with <T>` (SPEC-045
// AC-045-56): runs the real-model perf test. With `--explain` it measures the swap and the
// concurrent run of an explanation model next to the translation model.
//
// `pnpm eval:perf -- --tcache` (SPEC-037 NFR-037-03 / 09): frame memory A -> B -> A and the disk
// memory after a restart.
//
// Model files come from the environment, as for the single-model run:
//   FLASHTRANS_PERF_MODEL          GGUF of T (`--with`)
//   FLASHTRANS_PERF_EXPLAIN_MODEL  GGUF of E (`--explain`)
//   FLASHTRANS_PERF_MODEL_ID       catalog id of the translation model; required when the GGUF
//                                  is not named after it (e.g. `<id>/model.gguf` in app data)
//   FLASHTRANS_LLAMA_SERVER        absolute path of llama-server

import { spawnSync } from "node:child_process";

/** @returns {{ explain?: string, with?: string, tcache?: boolean, rest: string[] }} */
export function parseArgs(argv) {
  const out = { rest: [] };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--explain") out.explain = argv[++i];
    else if (argv[i] === "--with") out.with = argv[++i];
    else if (argv[i] === "--tcache") out.tcache = true;
    else out.rest.push(argv[i]);
  }
  return out;
}

/** The cargo command and extra environment for the arguments. */
export function plan(argv) {
  const a = parseArgs(argv);
  if (a.tcache) {
    // SPEC-037 NFR-037-03 (A -> B -> A) and NFR-037-09 (restart); needs FLASHTRANS_PERF_MODEL
    // and FLASHTRANS_PERF_MODEL_ID (see the header of tests/perf_tcache.rs).
    return {
      args: ["test", "-p", "flashtrans-ai", "--test", "perf_tcache", "--", "--ignored", "--nocapture"],
      env: {},
    };
  }
  if (a.explain === undefined) {
    return {
      args: ["test", "-p", "flashtrans-ai", "--test", "perf_real", "--", "--ignored", "--nocapture"],
      env: {},
    };
  }
  if (!a.explain || !a.with) throw new Error("usage: pnpm eval:perf -- --explain <E> --with <T>");
  return {
    args: ["test", "-p", "flashtrans-ai", "--test", "perf_explain", "--", "--ignored", "--nocapture"],
    env: { FLASHTRANS_PERF_EXPLAIN_ID: a.explain, FLASHTRANS_PERF_MODEL_ID: a.with },
  };
}

const isMain = process.argv[1] && import.meta.url === new URL(`file://${process.argv[1]}`).href;
if (isMain) {
  let p;
  try {
    p = plan(process.argv.slice(2));
  } catch (e) {
    console.error(e.message);
    process.exit(2);
  }
  const r = spawnSync("cargo", p.args, { stdio: "inherit", env: { ...process.env, ...p.env } });
  process.exit(r.status ?? 1);
}
