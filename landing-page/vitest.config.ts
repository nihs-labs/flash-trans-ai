// getViteConfig gives the tests the Astro vite plugins, so `.astro` components can be rendered
// with the Container API (download-render.test.ts).
import { getViteConfig } from "astro/config";

export default getViteConfig({
  test: {
    include: ["src/**/*.test.ts", "scripts/**/*.test.mjs"],
    globalSetup: ["./src/test/global-setup.ts"],
    setupFiles: ["./src/test/no-network.ts"],
    testTimeout: 30_000,
  },
});
