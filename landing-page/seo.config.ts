// Site-wide SEO / GEO settings (SPEC-016). Change values here, not in pages.

export type BotPolicy = "allow" | "disallow";

export interface SeoConfig {
  /** Production origin, no trailing slash. Domain is still to be confirmed (SPEC-016 Q1). */
  site: string;
  /**
   * Base URL of the project server (SPEC-012) used at build time for release notes.
   * Empty = do not call the API, use the snapshot in `src/data/releases/` (AC-016-15).
   */
  apiUrl: string;
  /** robots.txt policy for AI crawlers (AC-016-12). Default: allow, so answers can cite us. */
  aiBots: Record<string, BotPolicy>;
  /** Cookieless analytics only (AC-016-17). Empty token / domain = no analytics script at all. */
  analytics:
    | { provider: "none" }
    | { provider: "cloudflare"; token: string }
    | { provider: "plausible"; domain: string };
}

const env = (key: string): string => (typeof process !== "undefined" ? (process.env[key] ?? "") : "");

/**
 * Sub-path the site is served from, e.g. `/flash-trans-ai/` on GitHub Pages.
 * Always starts and ends with `/`; unset = `/`.
 */
export function normalizeBase(raw: string): string {
  const t = raw.trim().replace(/^\/+|\/+$/g, "");
  return t ? `/${t}/` : "/";
}
export const base: string = normalizeBase(env("LANDING_BASE"));

const config: SeoConfig = {
  site: env("LANDING_SITE_URL") || "https://flashtrans.app",
  apiUrl: env("FLASHTRANS_API_URL"),
  aiBots: {
    GPTBot: "allow",
    "OAI-SearchBot": "allow",
    "ChatGPT-User": "allow",
    ClaudeBot: "allow",
    "Claude-SearchBot": "allow",
    "Claude-User": "allow",
    PerplexityBot: "allow",
    "Perplexity-User": "allow",
    "Google-Extended": "allow",
    "Applebot-Extended": "allow",
    CCBot: "allow",
  },
  analytics: env("CF_ANALYTICS_TOKEN")
    ? { provider: "cloudflare", token: env("CF_ANALYTICS_TOKEN") }
    : { provider: "none" },
};

export default config;
