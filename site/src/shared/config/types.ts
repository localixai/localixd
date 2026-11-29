import type { Block } from '@/shared/ui';

/** A link by its words. `href` is a route of this site (`/docs`) or an address. */
export type NavLink = { label: string; href: string };

/** What the whole site knows about itself: content/site.ts. */
export type SiteConfig = {
  /** The product's name: the titles' suffix, what a screen reader is told a link goes to. */
  name: string;
  /** The landing's <title> and its link preview's. */
  title: string;
  /** One or two sentences: the meta description, the link preview. */
  description: string;
  /** Where the site is published, with no trailing slash: canonical URLs, the sitemap. */
  url: string;
  /** The product's repository. */
  github: string;
  /** The repository this site's sources are in, when it is not the product's: where "Edit this
   *  page" goes, and where a docs link to a repository file points. */
  source?: string;
  /** The install command, one tab per way in (a tab row shows only with several). */
  install: (readonly [label: string, command: string])[];
  /** The 1200×630 card every link preview shows, under public/. */
  image: { path: string; alt: string };
  /** The bar over every page: its links, on the right, and the one action after them, a filled
   *  pill. On a phone only the first link and the action show. */
  bar: { links: NavLink[]; action?: NavLink };
  /** Under every page: one line, and links. */
  footer: { note: string; links: NavLink[] };
  /** Who makes the product, and the page of everything they make: signed first in the footer,
   *  before its line, and the way there from every page. */
  maker?: NavLink;
  /** Where a visitor can pay toward the work, a tip page: a cup in the bar, beside its links, and
   *  the last of the footer's links. `label` is what the footer reads and what a screen reader is
   *  told of the cup. */
  support?: NavLink;
  /** Usage statistics: Google Analytics 4, loaded only after a visitor's yes on a small card
   *  (content/docs/analytics.md). `ga4` is the web stream's measurement id (`G-…`), `notice` the
   *  card's one sentence, `privacy` the page that says what is collected, `linker` the other
   *  domains whose sites share the measurement id, so a visitor going between them stays one
   *  visitor. Without it the site has no card, no footer link and no tag. */
  analytics?: { ga4: string; notice: string; privacy?: string; linker?: string[] };
  /** An IndexNow key (8 to 128 letters, digits and dashes): the build serves it at /<key>.txt, so
   *  the site's pages can be announced to Bing, Yandex and the other IndexNow engines the moment
   *  they change (content/docs/site-config.md). */
  indexnow?: string;
  /** schema.org data for the landing. */
  jsonLd?: Record<string, unknown>;
  /** The opening of llms.txt, as markdown; the docs' list follows it. */
  llms: string;
};

/** The docs' one table of contents: content/docs/nav.ts. A page is its file's name under
 *  content/docs without `.md`, reached at /docs/<name>; its title is its first heading and its
 *  description its first paragraph. */
export type DocsConfig = {
  /** The index at /docs. */
  index: { title: string; description: string };
  groups: { title: string; blurb: string; pages: string[] }[];
  /** Markdown under content/docs that is no page, and why: any other file there must be in a
   *  group, so a new doc is never left off the site unnoticed. */
  unlisted: Record<string, string>;
};

/** What a card shows beside its words. A picture or a video names its size in pixels, so its
 *  room is held before it loads. Files are under public/.
 *  - `terminal`: what a program printed, drawn from blocks (shared/ui's Panel);
 *  - `image`: a screenshot or a diagram, itself the link to the picture whole;
 *  - `video`: a short silent clip, played while it is in view;
 *  - `film`: a terminal session recorded with asciinema, played in a real terminal. */
export type Media =
  | { kind: 'terminal'; blocks: Block[]; label?: string }
  | { kind: 'image'; src: string; alt: string; width: number; height: number }
  | { kind: 'video'; src: string; label: string; width: number; height: number; poster?: string }
  | { kind: 'film'; src: string; label: string };

/** A card of the landing: a claim, and beside it what shows it. `tag` is a small label over the
 *  title; `text` marks code with backticks; `links` say where to read more. With no `media` the
 *  words take the card's whole width. */
export type Card = { tag?: string; title: string; text: string; media?: Media; links?: NavLink[] };

/** The landing: content/landing.ts. `code` between backticks in a text is drawn as code. A
 *  section left out is not drawn. */
export type LandingContent = {
  hero: {
    /** The headline: an optional first word on a chip, what follows it unbroken (a comma), and
     *  the rest. */
    /** `before`, then `chip` on the white chip with `after` (a comma) kept beside it, then
     *  `rest`. Every part but `rest` is optional: a headline with no chip is `rest` alone. */
    title: { before?: string; chip?: string; after?: string; rest: string };
    lede: string;
    /** Links shown as actions in place of the install command, the first one filled; the
     *  install steps then live in the closing alone. */
    links?: NavLink[];
    /** The small line under the install command; it takes [links](/docs). */
    under: string;
    /** A recorded terminal session (asciinema v3) under public/, and what it shows, in words. */
    film?: { src: string; label: string };
    /** The product's mark over the headline, beside its name: an image under public/ and its size
     *  in pixels, so its room is held before it loads. */
    logo?: { src: string; width: number; height: number };
    /** What a program printed or was sent, drawn as a terminal (shared/ui's Panel) where the
     *  recording would stand; shown instead of `film` when both are given. */
    panel?: { blocks: Block[]; label: string };
  };
  /** The cards, one sliding over another under their heading. `aside` is the short line at the
   *  heading's right. */
  loop: { title: string; aside?: string; cards: Card[] };
  /** The docs as columns, a column a group of content/docs/nav.ts, a row a page. */
  docs?: { title: string };
  /** The latest releases, read from CHANGELOG.md; `more` is the link at the heading's right. */
  releases?: { title: string; more?: NavLink };
  /** The page's end: how to start, in numbered steps, and where to go; the first link is the
   *  filled action. Its address on the page is `#start`. */
  closing: { title: string; aside?: string; steps: { title: string; text: string }[]; links: NavLink[] };
};
