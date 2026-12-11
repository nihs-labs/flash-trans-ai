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
pnpm downloads:update v<version>   # after a release: rewrite src/data/downloads.json from that GitHub release
```

Build-time variables: `LANDING_SITE_URL` (origin, no trailing slash), `LANDING_BASE` (sub-path, e.g. `/flash-trans-ai/`),
`LANDING_RELEASE_CHECK=1` (ask the GitHub API which installers the release really has; only the Pages workflow sets it,
with `GITHUB_TOKEN` for a higher rate limit; without it the build makes no network call and trusts the files that
`downloads:update` verified).

## After a release

1. `pnpm downloads:update v<version>` (needs network; `--from <file>` reads a saved API answer instead). It refuses drafts,
   non-app tags, a missing installer, two installers for one slot, and a version that goes backwards
   (`--force`) or a prerelease replacing a stable version (`--allow-prerelease`).
2. Check the diff of `src/data/downloads.json`, commit and push to `main`: the push builds and deploys the site.
3. On the deployed Download page, press the main button for each OS: the browser must download the file and stay on the page.

## Layout

| Path | Contents |
|------|----------|
| `seo.config.ts` | site origin and base, AI-crawler policy for robots.txt, cookieless analytics switch |
| `src/data/product.ts` | single source of product facts (name, description, OS, hardware requirements) |
| `src/data/downloads.json`, `src/data/downloads.ts` | installers of the shown release, the repository URL (declared only here) and the build-time release check |
| `scripts/update-downloads.mjs` | `downloads:update`: writes `downloads.json` from a GitHub release |
| `src/i18n/` | per-language URLs (`/`, `/en/`, `/ja/`) and every UI string |
| `src/content/{faq,guides,legal}/{vi,en,ja}/*.md` | FAQ, guides, policies |
| `src/pages/` | pages; `src/pages/*.ts` generate robots.txt, sitemap.xml, llms.txt and OG images |
| `src/styles/web-tokens.css`, `src/shared/tokens.css` | the only places raw colours may appear |
| `src/test/` | Vitest suites; test names carry the acceptance-criterion id they check |

## License

GPL-3.0-or-later — see [`../LICENSE`](../LICENSE).
