// robots.txt (AC-016-04, AC-016-12): search engines allowed; AI crawlers per seo.config.ts.
import type { SeoConfig } from "../../seo.config";

export function robotsTxt(cfg: Pick<SeoConfig, "site" | "aiBots">, base = "/"): string {
  const lines = ["User-agent: *", "Allow: /", ""];
  for (const [bot, policy] of Object.entries(cfg.aiBots)) {
    lines.push(`User-agent: ${bot}`, policy === "allow" ? "Allow: /" : "Disallow: /", "");
  }
  lines.push(
    `Sitemap: ${cfg.site.replace(/\/+$/, "")}${base === "/" ? "" : base.replace(/\/$/, "")}/sitemap.xml`,
    "",
  );
  return lines.join("\n");
}
