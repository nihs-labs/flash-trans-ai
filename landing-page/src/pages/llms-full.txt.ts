import type { APIRoute } from "astro";
import { getCollection } from "astro:content";
import { latestRelease } from "../data/releases";
import { llmsFullTxt } from "../lib/llms";
import { plainText, splitId } from "../lib/pages";

export const GET: APIRoute = async () => {
  const faq = (await getCollection("faq"))
    .sort((a, b) => a.data.order - b.data.order)
    .map((f) => ({ lang: splitId(f.id).lang, question: f.data.question, answer: plainText(f.body ?? "") }));
  const guides = (await getCollection("guides"))
    .sort((a, b) => a.data.order - b.data.order)
    .map((g) => ({
      ...splitId(g.id),
      title: g.data.title,
      description: g.data.description,
      answer: g.data.answer,
      steps: g.data.steps,
      body: plainText(g.body ?? ""),
    }));
  const help = (await getCollection("help"))
    .sort((a, b) => a.data.order - b.data.order)
    .map((h) => ({
      ...splitId(h.id),
      title: h.data.title,
      description: h.data.description,
      body: plainText(h.body ?? ""),
    }));
  return new Response(llmsFullTxt({ release: await latestRelease(), faq, guides, help }), {
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
};
