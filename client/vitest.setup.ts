import "@testing-library/jest-dom/vitest";
import { beforeEach } from "vitest";
import vi from "./src/lib/i18n/locales/vi.json";
import en from "./src/lib/i18n/locales/en.json";
import ja from "./src/lib/i18n/locales/ja.json";
import { __clearBundles, __registerBundles, __resetLocale } from "./src/lib/i18n/index.svelte";

// SPEC-030: the app text follows the UI language. Tests assert Vietnamese text unless they
// switch language themselves, so every test starts from `vi`. The three sets are registered as
// already loaded (AC-030-53) so `t()` / `setLocale` stay synchronous; loader tests clear them.
beforeEach(() => {
  __clearBundles();
  __registerBundles({ vi, en, ja });
  __resetLocale("vi");
});
