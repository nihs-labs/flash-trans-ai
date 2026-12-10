// Type check of `t()` keys (SPEC-030 AC-030-31). `svelte-check` compiles this file; the test in
// `i18n.test.ts` compiles it again without the `@ts-expect-error` line and expects exactly one error.
import { t } from "./index.svelte";

export const ok = t("settings.app_language");
export const withParams = t("tray.model", { name: "x" });

// @ts-expect-error a key that is not in the string set must not compile
export const bad = t("no.such.key.anywhere");
