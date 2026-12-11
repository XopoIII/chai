// Deployment address. The site lives in a project subdirectory of the user's Pages site,
// so the base path is part of every internal link; `scripts/build-docs-site.mjs` and
// `astro.config.mjs` read it here, and the two hand-written landing pages use it verbatim.
export const siteUrl = 'https://xopoiii.github.io';
export const basePath = '/chipai';
