// SPEC-055 AC-055-17: strings that belong to the retired license system and to the identifier of
// the edition that had one. The free build's main executable must hold none of them.
// Each string is joined from parts at run time so this very file does not match the
// no-license scanner (`scripts/no-license.test.mjs`).

export const RETIRED_EXE_STRINGS = [
  ["/v1", "license"].join("/"),
  ["device", "fp"].join("_"),
  ["device", "hash"].join("_"),
  ["License", "Required"].join(""),
  ["license", "preflight"].join("_"),
  ["FLASHTRANS", "LICENSE", "PUBKEY"].join("_"),
  ["com", "flashtrans", "ai"].join("."),
];
