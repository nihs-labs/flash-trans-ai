// Tauri doesn't have a Node.js server to do proper SSR
// so we use adapter-static with a fallback to index.html to put the site in SPA mode
// See: https://svelte.dev/docs/kit/single-page-apps
// See: https://v2.tauri.app/start/frontend/sveltekit/ for more info
export const ssr = false;

import { initLocale } from "$lib/i18n/index.svelte";

// SPEC-030 §6.1: SvelteKit renders only after `load`, so the first paint already has the strings
// of the language in use (AC-030-46).
export const load = async () => {
  await initLocale();
  return {};
};
