import type { APIRoute } from "astro";
import seo, { base } from "../../seo.config";
import { robotsTxt } from "../lib/robots";

export const GET: APIRoute = () =>
  new Response(robotsTxt(seo, base), { headers: { "Content-Type": "text/plain; charset=utf-8" } });
