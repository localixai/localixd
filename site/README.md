# The site

[localixd.localix.ai](https://localixd.localix.ai): the landing page of localixd, as a folder of the daemon's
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
| `public/` | the site | the logo (`logo.svg`, a copy of `../assets/logo.svg`), the icons, the link preview (`og.png`, drawn from `og-card.html`), the hero's film (`demo.cast`), `llms.txt`, `robots.txt` |
| `recording/` | the site | how `public/demo.cast` is recorded: the typed script, the take, the polish ([its README](recording/README.md)) |
| `src/`, `scripts/`, the configs | the template | change one only where the site cannot say it in `content/` |

## What the site says is the repository's

- **A figure** on the landing is a result file's in `../benches/results/` (AGENTS.md D8), and the
  card that quotes it links to that file. After a run that moves one, change it here in the same
  commit; never type one that no result holds.
- **The words** are the README's: a change of a command or a claim there changes `landing.ts`.
- **The docs** are `content/docs/`, published at `/docs` by the template's docs engine. Every
  `json`, `jsonl` and `toml` example in them is checked against the protocol's schemas by
  `cargo test -p localixd-conformance --test docs` from the repository's root; `docs/` at the root
  keeps only `development.md`, for people working on localixd.
- **The hero's film** is a real session recorded with asciinema, never staged or edited by hand;
  to change it, record again (`recording/take.sh`, [recording/README.md](recording/README.md)).

## What differs from a site cloned from the template

- **The hero takes two more fields**, `logo` (the mark and the name over the headline) and
  `panel` (a terminal drawn from blocks, shown instead of the film when given; unused now that
  the hero plays `demo.cast`): `src/shared/config/types.ts`, `src/widgets/hero/Hero.tsx` and
  `Hero.css`. A sync that changes those files may stop on them; keep both fields when resolving,
  until the template has them.
- **No releases list**: there is no `CHANGELOG.md` in this folder, so the section is not drawn.

## Publishing

A push to `main` that changes `site/` deploys it: `../.github/workflows/site.yml` runs `npm ci && npm
run check` here and puts `dist/` on the Cloudflare Pages project `localixd`, which
serves `localixd.localix.ai`.
