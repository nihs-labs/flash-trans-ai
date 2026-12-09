// Sub-path support: one helper puts the site base in front of every root-absolute URL.
import { base } from "../../seo.config";

/** Site base: `/` by default, `/flash-trans-ai/` on GitHub Pages. */
export const BASE: string = base;

/** Root-absolute path (`/x/`) → same path under the base. Idempotent; external / relative URLs unchanged. */
export function withBase(path: string, b: string = BASE): string {
  if (!path.startsWith("/") || path.startsWith("//")) return path;
  if (b === "/") return path;
  if (path === b.slice(0, -1) || path.startsWith(b)) return path;
  return `${b.slice(0, -1)}${path}`;
}

/** Inverse of `withBase` for a URL pathname. */
export function stripBase(pathname: string, b: string = BASE): string {
  if (b === "/") return pathname;
  if (pathname === b.slice(0, -1)) return "/";
  return pathname.startsWith(b) ? pathname.slice(b.length - 1) : pathname;
}
