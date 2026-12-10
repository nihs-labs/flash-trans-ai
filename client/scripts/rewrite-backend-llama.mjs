// Backend of `pnpm eval --only rewrite` for a real model (SPEC-041 §6.5, NFR-041-01, 02), run on a
// dev machine, never in CI. The prompt is the app's own `rewrite_prompt` (Rust example
// `rewrite_eval prompt`, tokens from the dictionary pack); the answer comes from a running
// `llama-server` and the time to the first text and to the end is measured.
//
//   FLASHTRANS_LLAMA_URL=http://127.0.0.1:8080 FLASHTRANS_DICT_PACK=<pack dir> \
//     pnpm eval --only rewrite --backend scripts/rewrite-backend-llama.mjs --model <id> --write-report
//
// Start `llama-server` with the GGUF of the model first; `--model <id>` only picks the prompt family.

import { spawn } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");

/** The chat payload of the app for one question, from the Rust example. */
export function cargoPayload({ pack, model, lang, register, sentence }) {
  return new Promise((resolve, reject) => {
    const child = spawn(
      "cargo",
      [
        "run",
        "-q",
        "-p",
        "flashtrans-ai",
        "--example",
        "rewrite_eval",
        "--",
        "prompt",
        "--pack",
        pack,
        "--model",
        model,
        "--register",
        register,
        "--lang",
        lang,
        "--sentence",
        sentence,
      ],
      { cwd: ROOT, stdio: ["ignore", "pipe", "inherit"] },
    );
    let out = "";
    child.stdout.on("data", (d) => (out += d));
    child.on("error", reject);
    child.on("close", (code) =>
      code === 0 ? resolve(JSON.parse(out)) : reject(new Error(`rewrite_eval prompt thoát với mã ${code}`)),
    );
  });
}

/** Text deltas of a chat completion stream (server-sent events). */
async function* deltas(body) {
  const decoder = new TextDecoder();
  let buffer = "";
  for await (const chunk of body) {
    buffer += decoder.decode(chunk, { stream: true });
    let i;
    while ((i = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, i).trim();
      buffer = buffer.slice(i + 1);
      if (!line.startsWith("data:")) continue;
      const data = line.slice(5).trim();
      if (data === "[DONE]") return;
      try {
        const text = JSON.parse(data).choices?.[0]?.delta?.content;
        if (text) yield text;
      } catch {
        /* a partial line: ignore */
      }
    }
  }
}

/**
 * @param {{ url: string, pack?: string, payloadFor?: Function, fetchImpl?: typeof fetch, now?: () => number }} o
 * @returns {(q: {model: string, lang: string, register: string, sentence: string}) => Promise<{raw: string, first_chunk_ms: number | null, done_ms: number}>}
 */
export function createLlamaBackend({
  url,
  pack,
  payloadFor = cargoPayload,
  fetchImpl = fetch,
  now = () => performance.now(),
}) {
  return async (q) => {
    if (!url) throw new Error("đặt FLASHTRANS_LLAMA_URL (llama-server đang chạy)");
    const { payload, max_tokens } = await payloadFor({ pack, ...q });
    const t0 = now();
    const res = await fetchImpl(`${url}/v1/chat/completions`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ ...payload, max_tokens, stream: true, temperature: 0.1 }),
    });
    if (!res.ok) throw new Error(`llama-server trả ${res.status}`);
    let raw = "";
    let first = null;
    for await (const text of deltas(res.body)) {
      if (first === null) first = now() - t0;
      raw += text;
    }
    return { raw, first_chunk_ms: first, done_ms: now() - t0 };
  };
}

export default createLlamaBackend({
  url: process.env.FLASHTRANS_LLAMA_URL,
  pack: process.env.FLASHTRANS_DICT_PACK,
});
