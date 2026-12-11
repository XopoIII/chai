// English interface strings for the documentation site. The Russian mirror lives in
// `ru.mjs`; the generator reads both and `astro.config.mjs` reads the locale label.
export const en = {
  localeLabel: 'English',
  groups: {
    start: 'Start',
    region: 'In a locked region',
    guides: 'Guides',
    reference: 'Reference',
    troubleshooting: 'Troubleshooting',
    releases: 'Release notes',
    blog: 'Blog',
  },
  pages: {
    overview: 'Overview',
    docs: 'Documentation',
    'antigravity-in-russia': 'Antigravity in Russia',
    'antigravity-not-available-in-your-country': 'Not available in your country',
    'gemini-in-russia': 'Gemini in Russia',
    comparison: 'Comparison',
    'antigravity-errors': 'Error index',
    verify: 'Verify the setup',
    faq: 'FAQ',
    'browser-web': 'Browser access',
    service: 'Service',
    relays: 'Relays',
    homebrew: 'Homebrew',
    patch: 'Patch',
    tooling: 'Tooling',
    json: 'JSON output',
    troubleshooting: 'Troubleshooting',
    releases: 'Release notes',
    blog: 'Blog',
  },
  descriptions: {
    docs: 'The documentation table of contents: troubleshooting, relays, the service, the patch, browser access, Homebrew, tooling and the JSON shapes.',
    releases: 'Every chipai release, newest first.',
    blog: 'The failures people search for, and what actually fixes them.',
    'antigravity-in-russia':
      'Russia is not a supported country for Antigravity. Which refusal is the network, which is the account, and what chipai can and cannot change.',
    'antigravity-not-available-in-your-country':
      'Antigravity says it is not available in your country, or the API answers 400. Which of the four messages belongs to the network and which to the account.',
    'gemini-in-russia':
      'Gemini, AI Studio and the API answer independently. How the browser path works, why secure DNS beats it, and what only the account can fix.',
    comparison:
      'chipai, patch-and-Smart-DNS tools, a full VPN and a hand-written hosts file: scope, TLS, rollback and what none of them changes.',
    'antigravity-errors':
      'Every Antigravity refusal in one table, sorted by the layer that owns it: network, local build, account or quota.',
    verify:
      'Five commands that turn "it does not work" into a named layer, and how to read each row of chipai status.',
    faq:
      'Is chipai a VPN, does it read traffic, does it change the account, is it free: short answers to the questions that come first.',
  },
  labels: {
    allPosts: 'All posts',
  },
  noPosts: 'No posts yet.',
};
