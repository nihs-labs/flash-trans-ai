// Build-time flag of the Develop menu (SPEC-043 section 1.1).

/**
 * `true` only when Tauri says this is a debug build (`TAURI_ENV_DEBUG === "true"`).
 * Anything else (unset, "false", "1") is a release build.
 * @param {Record<string, string | undefined>} env
 * @returns {boolean}
 */
export function devToolsFlag(env) {
  return env.TAURI_ENV_DEBUG === "true";
}
