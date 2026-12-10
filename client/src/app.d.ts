// Build-time constant set in vite.config.js (SPEC-043): true only for debug builds
// (`tauri dev`, `tauri build --debug`). Code of the Develop menu is loaded through
// `import()` inside `if (__FLASHTRANS_DEV_TOOLS__)` so release bundles drop it.
declare const __FLASHTRANS_DEV_TOOLS__: boolean;
