import { defineCollection } from 'astro:content';
import { docsLoader, i18nLoader } from '@astrojs/starlight/loaders';
import { docsSchema, i18nSchema } from '@astrojs/starlight/schema';
import { z } from 'astro/zod';

// Starlight runs GitHub's slugger over every path segment by default, which turns
// `releases/0.18.1` into `releases/0181`. A release version belongs in the URL, so the id
// is the path without its extension, unless the page carries an explicit `slug`.
const generateId = ({ entry, data }: { entry: string; data: Record<string, unknown> }) => {
  if (typeof data.slug === 'string') return data.slug;
  // `ru/index.mdx` is the Russian landing page: its id is `ru`, the same way the default
  // generator strips `/index` from a section page. The root `index` is left for Starlight.
  return entry.replace(/\.(md|mdx)$/, '').replace(/\/index$/, '');
};

// `slug` is not part of Starlight's schema, but the docs loader reads it before the schema
// runs and the link validator uses it for its own file ids, so both sides agree on the URL.
const schema = docsSchema({
  extend: z.object({
    slug: z.string().optional(),
    // Publication date, emitted for blog posts and release notes; it feeds the
    // `BlogPosting`/`TechArticle` structured data.
    date: z.string().optional(),
    // Question and answer pairs lifted from the page's own headings, emitted as `FAQPage`.
    faq: z.array(z.object({ q: z.string(), a: z.string() })).optional(),
    // Steps lifted from the ordered list under `## Steps`, emitted as `HowTo`.
    howto: z.array(z.object({ name: z.string(), text: z.string() })).optional(),
  }),
});

export const collections = {
  docs: defineCollection({ loader: docsLoader({ generateId }), schema }),
  i18n: defineCollection({ loader: i18nLoader(), schema: i18nSchema() }),
};
