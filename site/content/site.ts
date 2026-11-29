import type { SiteConfig } from '@/shared/config';

// What the site knows about itself: the daemon's name, where the site is published, the
// repository, how the daemon is installed.
const GITHUB = 'https://github.com/localixai/localixd';
const URL = 'https://localixd.localix.ai';
const DOCS = `${GITHUB}/blob/main/docs`;
const DESCRIPTION =
  'localixd runs on your machine and puts all your coding agents behind one endpoint, with the sign-ins and plans you already have. Connect from an editor, or from a phone or a browser over a link encrypted end to end.';

const site: SiteConfig = {
  name: 'localixd',
  // The family's pattern, "<Product>: <its line>".
  title: 'localixd: the unified interface for coding agents',
  description: DESCRIPTION,
  url: URL,
  github: GITHUB,
  // The two ways the README's quick start gives: install.sh at dl.localix.ai, and the npm launcher.
  install: [
    ['macOS and Linux', 'curl -fsSL https://dl.localix.ai/install.sh | sh'],
    ['npm', 'npx localixd'],
  ],
  image: {
    path: '/og.png',
    alt: 'localixd, the unified interface for coding agents: localixd harnesses lists Claude Agent, Codex and OpenCode, all ready behind one endpoint',
  },
  bar: {
    links: [
      { label: 'Docs', href: `${DOCS}/quickstart.md` },
      { label: 'Why', href: '/#loop-title' },
      { label: 'GitHub', href: GITHUB },
    ],
    action: { label: 'Install', href: '/#start' },
  },
  maker: { label: 'Localix Lab', href: 'https://localix.ai' },
  support: { label: 'Buy us a coffee', href: 'https://buymeacoffee.com/localix' },
  footer: {
    note: 'localixd is MIT-licensed.',
    links: [
      { label: 'Docs', href: `${DOCS}/quickstart.md` },
      { label: 'GitHub', href: GITHUB },
      { label: 'Changelog', href: `${GITHUB}/blob/main/CHANGELOG.md` },
      { label: 'License', href: `${GITHUB}/blob/main/LICENSE` },
    ],
  },
  // The landing's WebSite gets these: what it is, beyond a page about it.
  jsonLd: {
    mainEntity: {
      '@type': 'SoftwareApplication',
      '@id': `${URL}/#app`,
      name: 'localixd',
      applicationCategory: 'DeveloperApplication',
      operatingSystem: 'macOS, Linux',
      url: `${URL}/`,
      description: DESCRIPTION,
      image: `${URL}/og.png`,
      license: 'https://opensource.org/licenses/MIT',
      isAccessibleForFree: true,
      offers: { '@type': 'Offer', price: '0', priceCurrency: 'USD' },
      codeRepository: GITHUB,
      programmingLanguage: 'Rust',
      sameAs: [GITHUB],
      author: { '@type': 'Organization', name: 'Localix Lab', url: 'https://localix.ai' },
    },
    inLanguage: 'en',
  },
  // Usage statistics: Google Analytics 4, only after a visitor's yes (the lab's one property).
  analytics: {
    ga4: 'G-Q8WCW7ZLDD',
    notice: 'We count visits with Google Analytics, only with your yes, to see which pages help.',
    privacy: 'https://localix.ai/privacy',
  },
  // IndexNow: the lab's one key, on every site (lab-seo indexnow announces their pages).
  indexnow: '11254c49281269eef603b4537b75fb4c',
  llms: `> ${DESCRIPTION}`,
};

export default site;
