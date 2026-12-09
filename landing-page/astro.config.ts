import { defineConfig } from "astro/config";
import seo, { base } from "./seo.config";
import { remarkBaseLinks } from "./src/lib/remark-base";

// Static site (SPEC-016): every page is plain HTML, readable without JavaScript.
export default defineConfig({
  site: seo.site,
  base,
  markdown: { remarkPlugins: [[remarkBaseLinks, { base }]] },
  trailingSlash: "always",
  build: { format: "directory", inlineStylesheets: "always" },
  compressHTML: true,
  devToolbar: { enabled: false },
  vite: {
    // Don't let esbuild look up a tsconfig that extends a file generated elsewhere.
    esbuild: { tsconfigRaw: '{"compilerOptions":{"target":"es2022","verbatimModuleSyntax":true}}' },
  },
});
