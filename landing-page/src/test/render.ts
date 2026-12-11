// Renders Astro components of the Download page with the Container API (no full site build).
import { experimental_AstroContainer as AstroContainer } from "astro/container";
import DownloadBody from "../components/DownloadBody.astro";
import DownloadButtons from "../components/DownloadButtons.astro";
import DownloadHero from "../components/DownloadHero.astro";
import type { DownloadsData, Resolved } from "../data/downloads";
import type { Lang } from "../i18n/langs";

/** The Download page content (version line, buttons, table, notes) as one HTML string. */
export async function renderDownloadPage(
  lang: Lang,
  data: DownloadsData,
  resolved: Resolved,
): Promise<string> {
  const c = await AstroContainer.create();
  const props = { lang, resolved };
  return [
    await c.renderToString(DownloadHero, { props: { ...props, data } }),
    await c.renderToString(DownloadBody, { props }),
  ].join("\n");
}

/** A home-page button variant (`hero` or `row`). */
export async function renderButtons(
  lang: Lang,
  variant: "hero" | "row",
  resolved: Resolved,
): Promise<string> {
  const c = await AstroContainer.create();
  return c.renderToString(DownloadButtons, { props: { lang, variant, resolved } });
}
