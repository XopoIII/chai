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
    'claude-not-available-in-your-country': 'Claude not available in your country',
    'chatgpt-not-available-in-your-country': 'ChatGPT not available in your country',
    'copilot-not-available-in-your-location': 'Copilot not available in your location',
    'grok-not-available-in-your-region': 'Grok not available in your region',
    comparison: 'Comparison',
    'antigravity-errors': 'Error index',
    verify: 'Verify the setup',
    faq: 'FAQ',
    'browser-web': 'Browser access',
    service: 'Service',
    relays: 'Relays',
    'relay-server': 'Own relay server',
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
    releases: 'Every chai release, newest first.',
    blog: 'The failures people search for, and what actually fixes them.',
    'antigravity-in-russia':
      'Russia is not a supported country for Antigravity. Which refusal is the network, which is the account, and what chai can and cannot change.',
    'antigravity-not-available-in-your-country':
      'Antigravity says it is not available in your country, or the API answers 400. Which of the four messages belongs to the network and which to the account.',
    'gemini-in-russia':
      'Gemini, AI Studio and the API answer independently. How the browser path works, why secure DNS beats it, and what only the account can fix.',
    'claude-not-available-in-your-country':
      'Claude refuses the session before it reads a prompt. Which refusal is the network, which is the account, and what a relay changes.',
    'chatgpt-not-available-in-your-country':
      'ChatGPT says it is not available in your country, or the sign-in loops on auth.openai.com. The layer, the hosts, and what a relay cannot fix.',
    'copilot-not-available-in-your-location':
      '403 forbidden: access denied or Copilot is not available in your location. Only the API hosts are blocked while github.com stays direct.',
    'grok-not-available-in-your-region':
      '403 This service is not available in your region from grok.com and the API. The layer, the hosts and the confirmation command.',
    comparison:
      'chai, patch-and-Smart-DNS tools, a full VPN and a hand-written hosts file: scope, TLS, rollback and what none of them changes.',
    'relay-server':
      'Running a VPS SNI relay for chai: nginx stream passthrough, allowlist, clean egress tunnel and automatic relay_rotate.',
    'antigravity-errors':
      'Every Antigravity refusal in one table, sorted by the layer that owns it: network, local build, account or quota.',
    verify:
      'Five commands that turn "it does not work" into a named layer, and how to read each row of chai status.',
    faq:
      'Is chai a VPN, does it read traffic, does it change the account, is it free: short answers to the questions that come first.',
  },
  labels: {
    allPosts: 'All posts',
  },
  noPosts: 'No posts yet.',
};
