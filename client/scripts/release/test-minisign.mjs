// Ho tro test (khong phai test): sinh cap khoa va chu ky dung dinh dang minisign cua Tauri updater.
import { createHash, generateKeyPairSync, sign } from "node:crypto";

/** Cap khoa moi: { pubB64 (nhu plugins.updater.pubkey), sign(data) -> noi dung .sig, raw32 }. */
export function makeKeypair(keyId = Buffer.from("0123456789abcdef", "hex").subarray(0, 8)) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const raw32 = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const pubLine = Buffer.concat([Buffer.from("Ed"), keyId, raw32]).toString("base64");
  const pubB64 = Buffer.from(`untrusted comment: minisign public key\n${pubLine}\n`).toString("base64");
  return {
    pubB64,
    raw32,
    sign(data) {
      const sig = sign(null, createHash("blake2b512").update(data).digest(), privateKey);
      const line = Buffer.concat([Buffer.from("ED"), keyId, sig]).toString("base64");
      const trusted = "timestamp:1";
      const global = sign(null, Buffer.concat([sig, Buffer.from(trusted)]), privateKey).toString("base64");
      const text = `untrusted comment: signature from tauri secret key\n${line}\ntrusted comment: ${trusted}\n${global}\n`;
      return Buffer.from(text).toString("base64");
    },
  };
}
