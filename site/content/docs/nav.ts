import type { DocsConfig } from '@/shared/config';

// The docs' table of contents. Every markdown file under content/docs is a page listed here, in
// a group, or is named under `unlisted` with why: a file in neither fails the build. Every
// `jsonl`, `json` and `toml` example in these pages is checked against the protocol's schemas by
// the repository's tests (crates/conformance/tests/docs.rs).
const docs: DocsConfig = {
  index: {
    title: 'localixd docs',
    description:
      'How to install and run localixd, add your agents, let other devices in, and speak its protocol from a client of your own.',
  },
  groups: [
    {
      title: 'Start',
      blurb: 'From nothing to a client talking to your agents.',
      pages: ['quickstart', 'running'],
    },
    {
      title: 'Agents and devices',
      blurb: 'Which agents run, how they are added, and who may reach them.',
      pages: ['harnesses', 'devices'],
    },
    {
      title: 'Protocol',
      blurb: 'What a client says to localixd, the TypeScript SDK that says it, and what crosses the encrypted link.',
      pages: ['protocol', 'sdk', 'versions', 'link'],
    },
  ],
  unlisted: {},
};

export default docs;
