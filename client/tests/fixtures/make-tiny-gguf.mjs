// SPEC-057 AC-057-23: a tiny GGUF v3 file (metadata only, 0 tensors, a few hundred bytes) written by this script, so
// there is no third-party model and no license to carry. `llama-server -m tiny-vocab.gguf` reads the metadata and
// logs `llama_model_loader: loaded meta data with N key-value pairs and 0 tensors from <file>` before it stops for the
// missing tensors; that line is the proof that the (sandboxed) process could open and read the file.
// Usage: node tests/fixtures/make-tiny-gguf.mjs   (rewrites tiny-vocab.gguf next to this script)
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const T_UINT32 = 4;
const T_STRING = 8;
const ALIGN = 32;

const u32 = (n) => {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n);
  return b;
};
const u64 = (n) => {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(BigInt(n));
  return b;
};
const str = (s) => Buffer.concat([u64(Buffer.byteLength(s)), Buffer.from(s, "utf8")]);
const kvString = (k, v) => Buffer.concat([str(k), u32(T_STRING), str(v)]);
const kvU32 = (k, v) => Buffer.concat([str(k), u32(T_UINT32), u32(v)]);

/** The bytes of the fixture (deterministic). */
export function buildTinyGguf() {
  const kvs = [
    kvString("general.architecture", "llama"),
    kvString("general.name", "flashtransai-sandbox-fixture"),
    kvString("general.license", "CC0-1.0"),
    kvU32("general.alignment", ALIGN),
  ];
  const head = Buffer.concat([Buffer.from("GGUF", "latin1"), u32(3), u64(0), u64(kvs.length), ...kvs]);
  const pad = (ALIGN - (head.length % ALIGN)) % ALIGN;
  return Buffer.concat([head, Buffer.alloc(pad)]);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const out = join(dirname(fileURLToPath(import.meta.url)), "tiny-vocab.gguf");
  writeFileSync(out, buildTinyGguf());
  console.log(`wrote ${out}`);
}
