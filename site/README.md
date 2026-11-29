# The site

localixd.localix.ai (not published yet): the landing page of localixd, as a folder of the daemon's
repository. It was made from the [llx-sitekit](https://github.com/rsaryev/llx-sitekit) template
(its commit `49bf15a`, `sitekit.synced` in `package.json`) and keeps the template's layout, so
[AGENTS.md](AGENTS.md) here holds for every change in this folder.

```sh
cd site
npm ci
npm run dev          # http://localhost:5173
npm run check        # the layers, the types, the build
npm run sync         # the template's changes since sitekit.synced, as a patch
```

## What is whose

| Path | Owner | |
| --- | --- | --- |
| `content/` | the site | `site.ts` (name, address, install, structured data, analytics), `landing.ts` (the landing's words and its terminals), `docs/nav.ts` (empty: below), `theme.css` |
| `public/` | the site | the logo (`logo.svg`, a copy of `../assets/logo.svg`), the icons, the link preview (`og.png`, drawn from `og-card.html`), `llms.txt`, `robots.txt` |
| `src/`, `scripts/`, the configs | the template | change one only where the site cannot say it in `content/` |

## What the site says is the repository's

- **A figure** on the landing is a result file's in `../benches/results/` (AGENTS.md D8), and the
  card that quotes it links to that file. After a run that moves one, change it here in the same
  commit; never type one that no result holds.
- **The words** are the README's: a change of a command or a claim there changes `landing.ts`.
- **The docs** are the repository's `docs/` and `llms.txt`; the site links to them on GitHub and
  has no docs pages of its own, so the template's docs engine builds no `/docs`.
- **The hero's ACP exchange**: the `initialize` answer is what `localixd acp --embedded` printed
  (0.1.0, no agent added), cut to the fields shown; the requests are the shapes the README gives.

## What differs from a site cloned from the template

- **The hero takes two more fields**, `logo` (the mark and the name over the headline) and
  `panel` (a terminal drawn from blocks, in place of a recording): `src/shared/config/types.ts`,
  `src/widgets/hero/Hero.tsx` and `Hero.css`. A sync that changes those files may stop on them;
  keep both fields when resolving, until the template has them.
- **No releases list**: there is no `CHANGELOG.md` in this folder, so the section is not drawn.

## Publishing

Not published yet. To publish: a Cloudflare Pages project, the DNS name `localixd.localix.ai`,
and a workflow at the repository's root (`.github/workflows/site.yml`, as tokendoctor's) that runs
`npm ci && npm run check` in `site/` and deploys `dist/`.
