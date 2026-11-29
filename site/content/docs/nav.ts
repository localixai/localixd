import type { DocsConfig } from '@/shared/config';

// The site has no docs pages of its own: the documentation lives in the repository's docs/ folder,
// next to the code it describes, and the landing links to it there. The engine still reads this
// file, so it says so with no groups.
const docs: DocsConfig = {
  index: {
    title: 'localixd docs',
    description: 'The documentation is in the docs/ folder of the localixd repository on GitHub.',
  },
  groups: [],
  unlisted: {},
};

export default docs;
