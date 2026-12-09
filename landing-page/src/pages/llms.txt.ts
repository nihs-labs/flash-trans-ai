import type { APIRoute } from "astro";
import { getCollection } from "astro:content";
import { latestRelease } from "../data/releases";
import { llmsTxt } from "../lib/llms";
import { splitId } from "../lib/pages";

export const GET: APIRoute = async () => {
  const guides = (await getCollection("guides"))
    .sort((a, b) => a.data.order - b.data.order)
    .map((g) => ({ ...splitId(g.id), title: g.data.title, description: g.data.description }));
  const help = (await getCollection("help"))
    .sort((a, b) => a.data.order - b.data.order)
    .map((h) => ({ ...splitId(h.id), title: h.data.title, description: h.data.description }));
  return new Response(llmsTxt(await latestRelease(), guides, help), {
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
};
