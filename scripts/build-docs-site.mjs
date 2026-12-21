#!/usr/bin/env node
/**
 * Generates the Starlight content tree from the repository documents.
 *
 * The markdown in `docs/` and the top-level READMEs stay the single source of truth: the
 * site is another view of them, never a copy that can drift. Every run rebuilds
 * `site/src/content/docs` from scratch; that directory is ignored by git, so a stale page
 * cannot survive a rename.
 *
 * A link that cannot be mapped to a page route or to a repository file fails the run. That
 * is deliberate: a site build that silently drops an internal link is worse than no site.
 *
 * Usage: node scripts/build-docs-site.mjs
 */

import { existsSync } from 'node:fs';
import { mkdir, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { en } from '../site/i18n/en.mjs';
import { ru } from '../site/i18n/ru.mjs';
import { basePath } from '../site/site.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SITE_DIR = path.join(ROOT, 'site');
const CONTENT_DIR = path.join(SITE_DIR, 'src', 'content', 'docs');
const SIDEBAR_FILE = path.join(SITE_DIR, 'src', 'sidebar.generated.mjs');
const REPOSITORY = 'https://github.com/XopoIII/chai';
const RAW = 'https://raw.githubusercontent.com/XopoIII/chai';
const BRANCH = 'main';
const LOCALES = ['en', 'ru'];
const LINK = /(!?)\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g;

/** Navigation and index labels; `site/i18n/<locale>.mjs` holds both languages. */
const LABELS = { en, ru };

/** Pages are collected first and written second: links need the complete route table. */
const pages = [];
const pageBySource = new Map();
let failed = false;

function fail(message) {
  failed = true;
  console.error(`build-docs-site: ${message}`);
}

function routeFor(locale, slug) {
  return `/${locale === 'en' ? '' : `${locale}/`}${slug}/`.replace(/\/{2,}/g, '/');
}

function assertRelative(route) {
  if (!route.startsWith('/') || !route.endsWith('/')) {
    throw new Error(`route ${route} must start and end with a slash`);
  }
  return route;
}

/**
 * Absolute link inside the deployed site. Starlight's link validator checks an absolute
 * internal link against the built page set; a relative one is reported as unvalidated, and
 * the same page URL is not reliable as a file-relative path once a page is generated into a
 * different directory than its source.
 */
function linkTo(route, anchor = '') {
  return `${basePath}${route}${anchor}`;
}

function takeTitle(source, text) {
  const match = /^#\s+(.+?)\s*$/m.exec(text);
  if (!match) {
    fail(`${source}: there is no level-one heading to use as the page title`);
    return { title: path.basename(source, '.md'), body: text };
  }
  const body = `${text.slice(0, match.index)}${text.slice(match.index + match[0].length)}`;
  return { title: match[1].trim(), body: body.replace(/^\n+/, '') };
}

/** Drops the "English / Russian" switch line; Starlight renders its own language picker. */
function stripLanguageSwitch(body) {
  const lines = body.split('\n');
  let seen = 0;
  for (let index = 0; index < lines.length && seen < 3; index += 1) {
    if (!lines[index].trim()) continue;
    seen += 1;
    if (/\[(English|Russian)\]\(/.test(lines[index])) {
      lines.splice(index, 1);
      break;
    }
  }
  return lines.join('\n');
}

function describe(body) {  const blocks = body.split(/\n\s*\n/);
  for (const block of blocks) {
    const text = block.trim();
    if (!text || text.startsWith('#') || text.startsWith('```') || text.startsWith('|')) continue;
    if (/^[-*]\s/.test(text)) continue;
    const plain = text
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/[*_`]/g, '')
      .replace(/[<>]/g, '')
      .replace(/\s+/g, ' ')
      .trim();
    if (!plain) continue;
    if (plain.length <= 158) return plain;
    const cut = plain.slice(0, 158);
    return `${cut.slice(0, cut.lastIndexOf(' ') + 1).trim()}...`;
  }
  return '';
}

/**
 * Question and answer pairs taken from `##`/`###` headings that end with a question mark.
 * The first paragraph after the heading is the answer. Extracting them from the page itself
 * means the structured data cannot drift from the text a reader sees.
 */
function faqFrom(body) {
  const lines = body.split('\n');
  const pairs = [];
  for (let index = 0; index < lines.length; index += 1) {
    const heading = /^#{2,3}\s+(.*\?)\s*$/.exec(lines[index]);
    if (!heading) continue;
    const answer = [];
    for (let next = index + 1; next < lines.length; next += 1) {
      const line = lines[next];
      if (/^#{1,6}\s/.test(line)) break;
      if (!line.trim()) {
        if (answer.length) break;
        continue;
      }
      if (line.startsWith('```') || line.startsWith('|') || /^[-*]\s/.test(line)) break;
      answer.push(line);
    }
    const text = plainText(answer.join(' '));
    if (text) pairs.push({ q: plainText(heading[1]), a: text });
  }
  return pairs;
}

/**
 * Steps from the ordered list under a `## Steps` heading, for a `HowTo`. The first sentence
 * of a step becomes its name and the rest its text; a step without a sentence keeps its
 * whole text as the name.
 */
function howToFrom(body) {
  const lines = body.split('\n');
  // `Steps` is the English heading; its Russian mirror is written as escapes so this file
  // stays ASCII, and it names the same list. Only these two names are accepted, so an
  // ordinary numbered list in a guide never turns into a `HowTo`.
  const start = lines.findIndex((line) => /^##\s+(Steps|\u0428\u0430\u0433\u0438)\s*$/.test(line));
  if (start === -1) return [];
  const steps = [];
  let current = null;
  for (let index = start + 1; index < lines.length; index += 1) {
    const line = lines[index];
    if (/^#{1,2}\s/.test(line)) break;
    const item = /^\d+\.\s+(.*)$/.exec(line);
    if (item) {
      current = [item[1]];
      steps.push(current);
      continue;
    }
    if (!current) continue;
    if (!line.trim()) {
      current = null;
      continue;
    }
    current.push(line);
  }
  return steps
    .map((parts) => plainText(parts.join(' ')))
    .filter(Boolean)
    .map((text) => {
      const sentence = /^(.+?[.!?])\s+(.+)$/.exec(text);
      return sentence
        ? { name: sentence[1], text: sentence[2] }
        : { name: text.slice(0, 80), text };
    });
}

/** Plain text of a paragraph or a heading: link targets dropped, markup removed. */
function plainText(text) {
  return text
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/[*_`]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}

function parseFrontmatter(source, text) {
  if (!text.startsWith('---\n')) {
    fail(`${source}: a blog post must start with front matter (title, description, date)`);
    return { data: {}, body: text };
  }
  const end = text.indexOf('\n---', 4);
  if (end === -1) {
    fail(`${source}: front matter has no closing fence`);
    return { data: {}, body: text };
  }
  const data = {};
  for (const line of text.slice(4, end).split('\n')) {
    const match = /^([a-z][a-z0-9-]*):\s*(.*)$/i.exec(line.trim());
    if (!match) continue;
    let value = match[2].trim();
    if (
      (value.startsWith('"') && value.endsWith('"')) ||
      (value.startsWith("'") && value.endsWith("'"))
    ) {
      value = value.slice(1, -1);
    }
    data[match[1]] = value;
  }
  return { data, body: text.slice(end + 4).replace(/^\n+/, '') };
}

async function addDocumentPage({ source, locale, slug, kind, title, description, route }) {
  // Git on Windows checks files out with CRLF; normalize before splitting lines.
  const text = (await readFile(path.join(ROOT, source), 'utf8')).replace(/\r\n?/g, '\n');
  const parsed = takeTitle(source, text);
  const body = stripLanguageSwitch(parsed.body);
  const page = {
    source,
    locale,
    slug,
    kind,
    route: assertRelative(route ?? routeFor(locale, slug)),
    title: title ?? parsed.title,
    description: description ?? describe(body),
    body,
  };
  pageBySource.set(source, page);
  pages.push(page);
  return page;
}

async function addBlogPost({ source, locale, slug }) {
  const text = (await readFile(path.join(ROOT, source), 'utf8')).replace(/\r\n?/g, '\n');
  const { data, body } = parseFrontmatter(source, text);
  const title = data.title?.trim();
  if (!title) fail(`${source}: front matter has no title`);
  if (!data.date) fail(`${source}: front matter has no date`);
  if (!data.description) fail(`${source}: front matter has no description`);
  const page = {
    source,
    locale,
    slug,
    kind: 'post',
    route: assertRelative(routeFor(locale, slug)),
    title: title ?? slug,
    description: data.description ?? '',
    date: data.date ?? '',
    order: Number.parseInt(data.order ?? '', 10) || 0,
    body,
  };
  pageBySource.set(source, page);
  pages.push(page);
  return page;
}

function isFile(file) {
  return existsSync(path.join(ROOT, file));
}

/**
 * Maps one link target to the URL the site will serve. Relative `.md` links keep working
 * because every source page has a route; repository files that are not pages (LICENSE,
 * catalog.txt, install.sh) link to GitHub so a reader still reaches them.
 */
function resolveLink(source, raw, image) {
  const hashIndex = raw.indexOf('#');
  const target = hashIndex === -1 ? raw : raw.slice(0, hashIndex);
  const anchor = hashIndex === -1 ? '' : raw.slice(hashIndex);

  if (!target || /^(https?:|mailto:|tel:|data:)/i.test(target)) return raw;
  if (target.startsWith('/')) {
    fail(`${source}: ${raw} is an absolute link; the site lives under /chai, so write a relative one`);
    return raw;
  }

  let repoPath = path.posix.normalize(path.posix.join(path.posix.dirname(source), target));
  if (repoPath.startsWith('..')) {
    fail(`${source}: ${raw} leaves the repository`);
    return raw;
  }
  if (target.endsWith('/')) repoPath = path.posix.join(repoPath, 'README.md');

  const page = pageBySource.get(repoPath);
  if (page) return linkTo(page.route, anchor);

  if (isFile(repoPath)) {
    return image
      ? `${RAW}/${BRANCH}/${repoPath}${anchor}`
      : `${REPOSITORY}/blob/${BRANCH}/${repoPath}${anchor}`;
  }

  fail(`${source}: ${raw} points at ${repoPath}, which is neither a page nor a repository file`);
  return raw;
}

/** Rewrites markdown links outside fenced code blocks. */
function rewriteLinks(page) {
  const lines = page.body.split('\n');
  const output = [];
  let fenced = false;
  for (const line of lines) {
    if (/^\s*```/.test(line)) {
      fenced = !fenced;
      output.push(line);
      continue;
    }
    if (fenced) {
      output.push(line);
      continue;
    }
    output.push(
      line.replace(LINK, (whole, bang, text, target) =>
        `${bang}[${text}](${resolveLink(page.source, target, Boolean(bang))})`,
      ),
    );
  }
  page.body = output.join('\n');
}

function frontmatter(fields) {
  const lines = ['---'];
  for (const [key, value] of Object.entries(fields)) {
    if (value === undefined) continue;
    lines.push(`${key}: ${typeof value === 'object' ? JSON.stringify(value) : JSON.stringify(String(value))}`);
  }
  lines.push('---', '');
  return lines.join('\n');
}

function outputFile(route) {
  const slug = route.slice(1, -1);
  return path.join(CONTENT_DIR, slug ? `${slug}.md` : 'index.md');
}

function compareVersions(left, right) {
  const parse = (value) => value.split('.').map((part) => Number.parseInt(part, 10) || 0);
  const a = parse(left);
  const b = parse(right);
  for (let index = 0; index < Math.max(a.length, b.length); index += 1) {
    if ((a[index] ?? 0) !== (b[index] ?? 0)) return (a[index] ?? 0) - (b[index] ?? 0);
  }
  return 0;
}

function releaseDate(body) {
  const match = /(\d{4}-\d{2}-\d{2})/.exec(body.slice(0, 400));
  return match ? match[1] : '';
}

async function readMarkdownList(directory) {
  const absolute = path.join(ROOT, directory);
  if (!existsSync(absolute)) return [];
  const entries = await readdir(absolute, { withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile() && entry.name.endsWith('.md'))
    .map((entry) => entry.name)
    .sort();
}

async function collect() {
  await addDocumentPage({
    source: 'README.md',
    locale: 'en',
    slug: 'overview',
    kind: 'overview',
    title: LABELS.en.pages.overview,
  });
  await addDocumentPage({
    source: 'README.ru.md',
    locale: 'ru',
    slug: 'overview',
    kind: 'overview',
    title: LABELS.ru.pages.overview,
  });

  for (const name of await readMarkdownList('docs')) {
    if (name === 'README.md') continue;
    const slug = name.slice(0, -3);
    await addDocumentPage({
      source: `docs/${name}`,
      locale: 'en',
      slug,
      kind: 'doc',
      title: LABELS.en.pages[slug],
      description: LABELS.en.descriptions[slug],
    });
    if (isFile(`docs/ru/${name}`)) {
      await addDocumentPage({
        source: `docs/ru/${name}`,
        locale: 'ru',
        slug,
        kind: 'doc',
        route: routeFor('ru', slug),
        title: LABELS.ru.pages[slug],
        description: LABELS.ru.descriptions[slug],
      });
    }
  }

  await addDocumentPage({
    source: 'docs/README.md',
    locale: 'en',
    slug: 'docs',
    kind: 'doc',
    title: LABELS.en.pages.docs,
    description: LABELS.en.descriptions.docs,
  });
  await addDocumentPage({
    source: 'docs/ru/README.md',
    locale: 'ru',
    slug: 'docs',
    kind: 'doc',
    title: LABELS.ru.pages.docs,
    description: LABELS.ru.descriptions.docs,
  });

  const releases = [];
  for (const name of await readMarkdownList('docs/releases')) {
    const slug = name.slice(0, -3);
    const page = await addDocumentPage({
      source: `docs/releases/${name}`,
      locale: 'en',
      slug: `releases/${slug}`,
      kind: 'release',
    });
    page.title = page.title.replace(/^chai\s+/i, '');
    page.date = releaseDate(page.body);
    releases.push({ slug, page });
  }
  for (const name of await readMarkdownList('docs/ru/releases')) {
    const slug = name.slice(0, -3);
    const page = await addDocumentPage({
      source: `docs/ru/releases/${name}`,
      locale: 'ru',
      slug: `releases/${slug}`,
      kind: 'release',
      route: routeFor('ru', `releases/${slug}`),
    });
    page.title = page.title.replace(/^chai\s+/i, '');
    page.date = releaseDate(page.body);
    releases.push({ slug, page });
  }

  const posts = [];
  for (const name of await readMarkdownList('docs/blog')) {
    const slug = name.slice(0, -3);
    const page = await addBlogPost({ source: `docs/blog/${name}`, locale: 'en', slug: `blog/${slug}` });
    posts.push(page);
  }
  for (const name of await readMarkdownList('docs/ru/blog')) {
    const slug = name.slice(0, -3);
    const page = await addBlogPost({
      source: `docs/ru/blog/${name}`,
      locale: 'ru',
      slug: `blog/${slug}`,
      route: routeFor('ru', `blog/${slug}`),
    });
    posts.push(page);
  }

  const releasesSorted = [...new Set(releases.map((release) => release.slug))].sort(compareVersions).reverse();
  const postsSorted = posts.sort((left, right) => {
    // Newest first. The roadmap order breaks ties inside one publishing day, so a batch of
    // posts written together still reads in a deliberate sequence.
    if (left.date !== right.date) return right.date.localeCompare(left.date);
    if (left.order !== right.order) return left.order - right.order;
    return left.title.localeCompare(right.title);
  });

  return { releases: releasesSorted, posts: postsSorted };
}

function renderReleaseIndex(locale, versions) {
  const items = versions
    .map((version) => {
      const page = pages.find((candidate) => candidate.locale === locale && candidate.kind === 'release' && candidate.slug === `releases/${version}`);
      if (!page) return '';
      const date = page.date ? ` — ${page.date}` : '';
      return `- [${page.title}](${linkTo(page.route)})${date}`;
    })
    .filter(Boolean);
  return `${LABELS[locale].descriptions.releases}\n\n${items.join('\n') || LABELS[locale].noPosts}\n`;
}

function renderBlogIndex(locale, posts) {
  const items = posts
    .filter((post) => post.locale === locale)
    .map((post) => `- [${post.title}](${linkTo(post.route)}) — ${post.date}: ${post.description}`);
  return `${LABELS[locale].descriptions.blog}\n\n${items.join('\n') || LABELS[locale].noPosts}\n`;
}

function addIndexPage(locale, slug, title, description, body) {
  const page = {
    source: null,
    locale,
    slug,
    kind: 'index',
    route: assertRelative(routeFor(locale, slug)),
    title,
    description,
    body,
  };
  pages.push(page);
  return page;
}

function addLandingCopy() {
  return [
    ['site/content/index.mdx', path.join(CONTENT_DIR, 'index.mdx')],
    ['site/content/ru/index.mdx', path.join(CONTENT_DIR, 'ru', 'index.mdx')],
  ];
}

/** Starlight sidebar: every source page appears exactly once, in a stable reading order. */
function buildSidebar(releases) {
  const item = (locale, slug) => ({
    slug,
    label: LABELS[locale].pages[slug.split('/').pop()],
    translations: { ru: LABELS.ru.pages[slug.split('/').pop()] },
  });
  const group = (key, items) => ({
    label: LABELS.en.groups[key],
    translations: { ru: LABELS.ru.groups[key] },
    collapsed: false,
    items,
  });

  return [
    group('start', ['overview', 'docs', 'faq'].map((slug) => item('en', slug))),
    group(
      'region',
      [
        'antigravity-in-russia',
        'antigravity-not-available-in-your-country',
        'gemini-in-russia',
        'claude-not-available-in-your-country',
        'chatgpt-not-available-in-your-country',
        'copilot-not-available-in-your-location',
        'grok-not-available-in-your-region',
        'comparison',
      ].map((slug) => item('en', slug)),
    ),
    group('guides', ['browser-web', 'service', 'relays', 'relay-server', 'homebrew', 'patch'].map((slug) => item('en', slug))),
    group('reference', ['tooling', 'json'].map((slug) => item('en', slug))),
    group(
      'troubleshooting',
      ['troubleshooting', 'antigravity-errors', 'verify'].map((slug) => item('en', slug)),
    ),
    group('releases', ['releases', ...releases.map((version) => `releases/${version}`)].map((slug) => item('en', slug))),
    group('blog', ['blog'].map((slug) => item('en', slug))),
  ];
}

/**
 * Keeps the published `llms.txt` on the version the crate reports.
 *
 * Assistants repeat the version they read, so a stale line is a wrong fact that spreads.
 * The manifest is the only source: this runs before every build, and CI builds the site.
 */
async function syncLlmsVersion() {
  const manifest = await readFile(path.join(ROOT, 'Cargo.toml'), 'utf8');
  const version = /^version = "([^"]+)"$/m.exec(manifest)?.[1];
  if (!version) throw new Error('Cargo.toml has no package version');
  const file = path.join(SITE_DIR, 'public', 'llms.txt');
  const text = await readFile(file, 'utf8');
  const next = text.replace(/^Version: [^\s]+(?=\.)/m, `Version: ${version}`);
  if (next !== text) await writeFile(file, next, 'utf8');
}

async function main() {
  await syncLlmsVersion();
  const { releases, posts } = await collect();

  addIndexPage(
    'en',
    'releases',
    LABELS.en.pages.releases,
    LABELS.en.descriptions.releases,
    renderReleaseIndex('en', releases),
  );
  addIndexPage(
    'ru',
    'releases',
    LABELS.ru.pages.releases,
    LABELS.ru.descriptions.releases,
    renderReleaseIndex('ru', releases),
  );
  addIndexPage(
    'en',
    'blog',
    LABELS.en.pages.blog,
    LABELS.en.descriptions.blog,
    renderBlogIndex('en', posts),
  );
  addIndexPage(
    'ru',
    'blog',
    LABELS.ru.pages.blog,
    LABELS.ru.descriptions.blog,
    renderBlogIndex('ru', posts),
  );

  for (const page of pages) {
    if (page.kind !== 'index') rewriteLinks(page);
  }

  // Prepended after link rewriting: the back link is already a site URL, not a repository
  // path, so the rewriter must not try to resolve it.
  for (const post of posts) {
    const back = `[${LABELS[post.locale].labels.allPosts}](${linkTo(routeFor(post.locale, 'blog'))})`;
    post.body = `${back}\n\n${post.body.trim()}\n`;
  }

  if (failed) {
    throw new Error('the content tree was not written');
  }

  await rm(CONTENT_DIR, { recursive: true, force: true });
  await mkdir(CONTENT_DIR, { recursive: true });

  for (const page of pages) {
    const fields = {
      title: page.title,
      description: page.description,
      // A version contains dots, and the default id generator would drop them; an explicit
      // slug keeps `/releases/0.18.1/` while the link validator reads the same value.
      slug: page.kind === 'release' ? page.route.slice(1, -1) : undefined,
      editUrl: page.source ? `${REPOSITORY}/edit/${BRANCH}/${page.source}` : undefined,
    };
    if (page.kind === 'post') fields.sidebar = { hidden: true };
    if (page.kind === 'post' || page.kind === 'release') fields.date = page.date || undefined;
    const faq = faqFrom(page.body);
    if (faq.length > 0) fields.faq = faq;
    const howto = howToFrom(page.body);
    if (howto.length > 0) fields.howto = howto;
    const file = outputFile(page.route);
    await mkdir(path.dirname(file), { recursive: true });
    await writeFile(file, `${frontmatter(fields)}${page.body.trim()}\n`, 'utf8');
  }

  for (const [from, to] of addLandingCopy()) {
    await mkdir(path.dirname(to), { recursive: true });
    await writeFile(to, await readFile(path.join(ROOT, from), 'utf8'), 'utf8');
  }

  const sidebar = buildSidebar(releases);
  await writeFile(
    SIDEBAR_FILE,
    `// Generated by scripts/build-docs-site.mjs. Do not edit: run npm run build in site/.\nexport const sidebar = ${JSON.stringify(sidebar, null, 2)};\n`,
    'utf8',
  );

  const counts = LOCALES.map((locale) => `${locale}: ${pages.filter((page) => page.locale === locale).length} pages`).join(', ');
  console.log(`build-docs-site: ${counts}, ${posts.length} posts, ${releases.length} releases`);
}

await main();
