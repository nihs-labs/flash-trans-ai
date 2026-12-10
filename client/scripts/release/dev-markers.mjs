// SPEC-043: strings that exist only in debug builds (Develop menu). A release bundle / executable
// must contain none of them (AC-043-03, AC-043-05, NFR-043-03).

/** In the release executable (Rust side + the embedded frontend). */
export const DEV_EXE_MARKERS = [
  "ftai-dev-tools-v1",
  "dev_settings_get",
  "dev_settings_set",
  "dev-settings.json",
];

/** In the production frontend bundle (`client/build/`). */
export const DEV_BUILD_MARKERS = [
  "ftai-dev-tools-v1",
  "dev_settings_get",
  "dev_settings_set",
  "Đang giả lập gói",
  "Đang tắt kiểm license",
];

/**
 * Pure: names of the markers found in `bytes` (Buffer / string).
 * @param {Buffer | string} bytes
 * @param {string[]} markers
 * @returns {string[]}
 */
export function findMarkers(bytes, markers) {
  const buf = Buffer.isBuffer(bytes) ? bytes : Buffer.from(String(bytes), "utf8");
  return markers.filter((m) => buf.includes(Buffer.from(m, "utf8")));
}
