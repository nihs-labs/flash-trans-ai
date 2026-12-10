// ESLint flat config của client/ (SPEC-000 AC-000-21, thay bởi SPEC-024 AC-024-12).
// Bộ rule: recommended của @eslint/js, typescript-eslint, eslint-plugin-svelte;
// eslint-config-prettier tắt các rule định dạng (Prettier lo phần đó).
import js from "@eslint/js";
import prettier from "eslint-config-prettier";
import svelte from "eslint-plugin-svelte";
import globals from "globals";
import ts from "typescript-eslint";
import svelteConfig from "./svelte.config.js";

export default ts.config(
  {
    ignores: [
      "**/node_modules/",
      "**/build/",
      "**/dist/",
      "**/.svelte-kit/",
      "target/",
      "src-tauri/",
      "crates/",
      "contract/",
    ],
  },
  js.configs.recommended,
  ...ts.configs.recommended,
  ...svelte.configs.recommended,
  prettier,
  ...svelte.configs.prettier,
  {
    languageOptions: {
      // `__FLASHTRANS_DEV_TOOLS__`: constante lúc build của vite.config.js (SPEC-043).
      globals: { ...globals.browser, ...globals.node, __FLASHTRANS_DEV_TOOLS__: "readonly" },
    },
    rules: {
      // Cho phép biến / tham số cố ý bỏ qua bắt đầu bằng "_".
      "@typescript-eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_", caughtErrorsIgnorePattern: "^_" },
      ],
      // App Tauri là SPA không có base path (adapter-static, `paths.base` rỗng) nên `resolve()`
      // không đổi gì cho link nội bộ; rule này cũng báo nhầm link ngoài truyền qua biến.
      "svelte/no-navigation-without-resolve": "off",
    },
  },
  {
    files: ["**/*.svelte", "**/*.svelte.ts", "**/*.svelte.js"],
    languageOptions: {
      parserOptions: {
        projectService: false,
        extraFileExtensions: [".svelte"],
        parser: ts.parser,
        svelteConfig,
      },
    },
  },
);
