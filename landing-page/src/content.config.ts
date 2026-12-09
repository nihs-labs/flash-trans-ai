// Content collections (SPEC-016 §6): FAQ, guides, help and legal pages as Markdown, per language.
import { defineCollection } from "astro:content";
import { glob } from "astro/loaders";
import { z } from "astro/zod";

const date = z.string().regex(/^\d{4}-\d{2}-\d{2}$/);

const faq = defineCollection({
  loader: glob({ pattern: "*/*.md", base: "./src/content/faq" }),
  schema: z.object({
    question: z.string(),
    order: z.number(),
    updated: date,
    /** Shown in the FAQ section of the home page. */
    home: z.boolean().default(false),
  }),
});

const guides = defineCollection({
  loader: glob({ pattern: "*/*.md", base: "./src/content/guides" }),
  schema: z.object({
    title: z.string().max(60),
    description: z.string().min(70).max(160),
    /** Direct answer, first sentence of the article (AC-016-11). */
    answer: z.string(),
    order: z.number(),
    updated: date,
    /** Show product.latencyNote under the answer (guides that still mention movies, subtitles or games; SPEC-016 AC-016-36). */
    latencyNote: z.boolean().default(false),
    steps: z.array(z.object({ name: z.string(), text: z.string() })).min(2),
  }),
});

// Reference docs `/help/` (SPEC-023 AC-023-44): one Markdown per page and language; the anchors
// (`<h2 id="…">`) are written by hand so they are identical in vi / en / ja (AC-023-45).
const help = defineCollection({
  loader: glob({ pattern: "*/*.md", base: "./src/content/help" }),
  schema: z.object({
    title: z.string().max(60),
    description: z.string().min(70).max(160),
    order: z.number(),
    updated: date,
  }),
});

const legal = defineCollection({
  loader: glob({ pattern: "*/*.md", base: "./src/content/legal" }),
  schema: z.object({ updated: date }),
});

export const collections = { faq, guides, help, legal };
