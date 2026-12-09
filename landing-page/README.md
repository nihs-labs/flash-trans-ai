# landing-page

The FlashTransAI website: a static [Astro](https://astro.build) site in Vietnamese, English and Japanese,
published to GitHub Pages at <https://nihs-labs.github.io/flash-trans-ai/>.

This folder is self-contained: it needs only Node.js ≥ 22.12 and pnpm 10.

## Commands (run inside `landing-page/`)

```bash
pnpm install --frozen-lockfile
pnpm dev        # http://localhost:4321
pnpm build      # → dist/ (static HTML, OG images, sitemap, robots.txt, llms.txt)
pnpm preview
pnpm lint       # Prettier + ESLint
pnpm test       # Vitest: unit tests + checks over dist/ (builds first if needed)
pnpm test:all   # build → lint → test (what CI runs)
```

Build-time variables: `LANDING_SITE_URL` (origin, no trailing slash), `LANDING_BASE` (sub-path, e.g. `/flash-trans-ai/`).

## Layout

| Path | Contents |
|------|----------|
| `seo.config.ts` | site origin and base, AI-crawler policy for robots.txt, cookieless analytics switch |
| `src/data/product.ts` | single source of product facts (name, description, OS, hardware requirements) |
| `src/data/downloads.json`, `src/data/downloads.ts` | installers of the latest version and their GitHub Releases links |
| `src/i18n/` | per-language URLs (`/`, `/en/`, `/ja/`) and every UI string |
| `src/content/{faq,guides,legal}/{vi,en,ja}/*.md` | FAQ, guides, policies |
| `src/pages/` | pages; `src/pages/*.ts` generate robots.txt, sitemap.xml, llms.txt and OG images |
| `src/styles/web-tokens.css`, `src/shared/tokens.css` | the only places raw colours may appear |
| `src/test/` | Vitest suites; test names carry the acceptance-criterion id they check |

## License

GPL-3.0-or-later — see [`../LICENSE`](../LICENSE).
