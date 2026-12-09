// sitemap.xml with hreflang alternates and lastmod for every page × language (AC-016-04).
import type { APIRoute } from "astro";
import { LANGS, localePath } from "../i18n/langs";
import { absolute, alternates } from "../lib/seo";
import { sitePages } from "../lib/site-map";

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");

export const GET: APIRoute = async () => {
  const pages = await sitePages();
  const urls = pages.flatMap((p) =>
    LANGS.map((lang) => {
      const links = alternates(p.path)
        .map((a) => `<xhtml:link rel="alternate" hreflang="${a.hreflang}" href="${esc(a.href)}"/>`)
        .join("");
      return `<url><loc>${esc(absolute(localePath(lang, p.path)))}</loc><lastmod>${p.lastmod}</lastmod>${links}</url>`;
    }),
  );
  const xml = `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n${urls.join("\n")}\n</urlset>\n`;
  return new Response(xml, { headers: { "Content-Type": "application/xml; charset=utf-8" } });
};
