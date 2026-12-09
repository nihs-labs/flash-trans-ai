// /og/<lang>/<page>.png — one share image per page and language (AC-016-05).
import type { APIRoute, GetStaticPaths } from "astro";
import { getCollection } from "astro:content";
import seo from "../../../../seo.config";
import { LANGS, type Lang } from "../../../i18n/langs";
import { ui, type PageKey } from "../../../i18n/ui";
import { renderOg } from "../../../lib/og";
import { ogImagePath } from "../../../lib/seo";
import { sitePages } from "../../../lib/site-map";
import { splitId } from "../../../lib/pages";

export const getStaticPaths: GetStaticPaths = async () => {
  const guides = await getCollection("guides");
  const help = await getCollection("help");
  const out = [];
  for (const page of await sitePages()) {
    for (const lang of LANGS) {
      const t = ui(lang);
      let title: string;
      let kicker: string | undefined;
      if (page.key === "guide") {
        const g = guides.find(
          (e) => splitId(e.id).lang === lang && page.path.endsWith(`/${splitId(e.id).slug}/`),
        );
        title = g?.data.title ?? t.meta.guides.h1;
        kicker = t.meta.guides.h1;
      } else if (page.key === "helpPage") {
        const h = help.find(
          (e) => splitId(e.id).lang === lang && page.path.endsWith(`/${splitId(e.id).slug}/`),
        );
        title = h?.data.title ?? t.meta.help.h1;
        kicker = t.meta.help.h1;
      } else {
        title = t.meta[page.key as PageKey].h1;
      }
      const slug = ogImagePath(lang, page.path)
        .replace(`/og/${lang}/`, "")
        .replace(/\.png$/, "");
      out.push({ params: { lang, slug }, props: { lang, title, kicker } });
    }
  }
  return out;
};

export const GET: APIRoute = async ({ props }) => {
  const { lang, title, kicker } = props as { lang: Lang; title: string; kicker?: string };
  const footer = `${new URL(seo.site).host} · ${ui(lang).footer.tagline}`;
  const png = await renderOg({ title, kicker, footer });
  return new Response(new Uint8Array(png), { headers: { "Content-Type": "image/png" } });
};
