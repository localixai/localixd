import type { Block, Card, LandingContent, Media, Tone } from '@/shared/config';

// The landing's words, taken from the repository's README. Every figure is a result file's in
// ../benches/results/ (AGENTS.md D8), and each card that quotes one links to that file. The
// hero's film is a real session recorded with asciinema (public/demo.cast; how it is made and
// re-made: ../recording/README.md).
const GITHUB = 'https://github.com/localixai/localixd';
const BLOB = `${GITHUB}/blob/main`;
const DOCS = `${BLOB}/docs`;

const shell = (text: string): Block => ({ lang: 'shell', text });
const out = (text: string, tone: Tone = 'dim'): Block => ({ out: text, tone });
const terminal = (blocks: Block[], label?: string): Media => (label ? { kind: 'terminal', blocks, label } : { kind: 'terminal', blocks });

const CARDS: Card[] = [
  {
    tag: 'Why',
    title: 'One endpoint for every agent',
    text: 'A client connects once and reaches every agent you added. Adding another agent changes nothing in the client, which only gets a new name and icon to show.',
    links: [{ label: 'Agents', href: `${DOCS}/harnesses.md` }],
    media: terminal([
      shell(
        '$ localixd harness add claude-acp   # Claude Code\n$ localixd harness add codex-acp    # Codex\n$ localixd harness available        # every other agent the ACP registry lists',
      ),
    ]),
  },
  {
    tag: 'Why',
    title: 'Your machine, your sign-ins',
    text: 'The agents run as you, with the logins and plans you already pay for. Each session stays where its agent keeps it. The daemon remembers which session belongs to which agent, the titles you gave and each agent\'s last options, and keeps no conversation.',
    links: [{ label: 'Quick start', href: `${DOCS}/quickstart.md` }],
  },
  {
    tag: 'Why',
    title: 'Any device, encrypted end to end',
    text: 'A phone or a browser reaches the machine through a relay that passes along bytes it cannot read. The daemon dials out to the service you name, so the machine needs no open port.',
    links: [{ label: 'The link', href: `${DOCS}/link.md` }],
    media: terminal([
      shell('$ localixd link XXXX-XXXX-XXXX --service https://remote.example.com\n$ localixd serve'),
      out('# the code is the one the service shows when you add a machine'),
    ]),
  },
  {
    tag: 'Why',
    title: 'Access per device',
    text: 'Each device has its own grant: a profile, the folders and agents it may see, what it may do and what it must ask for. A grant is read on every call, and a revoked device loses its connections at once.',
    links: [{ label: 'The protocol', href: `${DOCS}/protocol.md` }],
    media: terminal([
      shell(
        '$ localixd devices add            # a code for one more browser\n$ localixd devices set <id> ...    # its profile, folders, agents\n$ localixd devices revoke <id>     # its connections close',
      ),
    ]),
  },
  {
    tag: 'Why',
    title: 'One small binary',
    text: 'A single Rust executable for macOS and Linux with nothing else to install, also on npm as `npx localixd`. While nothing happens, it runs no timer and polls nothing.',
  },
  {
    tag: 'Docs',
    title: 'The documentation',
    text: 'The docs live in the repository next to the code: the quick start, the protocol a client speaks and what localixd adds to it, how to add an agent, and how the link to a service is encrypted. `llms.txt` holds the same for a model.',
    links: [
      { label: 'Quick start', href: `${DOCS}/quickstart.md` },
      { label: 'Protocol', href: `${DOCS}/protocol.md` },
      { label: 'Agents', href: `${DOCS}/harnesses.md` },
      { label: 'The link', href: `${DOCS}/link.md` },
      { label: 'llms.txt', href: `${BLOB}/llms.txt` },
    ],
  },
];

const landing: LandingContent = {
  hero: {
    logo: { src: '/logo.svg', width: 48, height: 48 },
    title: { before: 'The', chip: 'unified', rest: 'interface for coding agents' },
    lede: 'localixd runs on your machine and puts all your coding agents behind one endpoint. Add Claude Code, Codex, OpenCode or any other ACP agent, and each one runs with the sign-in and plan you already have. Connect from an editor on the same machine, or from a phone or a browser anywhere, over a link encrypted end to end.',
    under: 'Recorded live in a terminal. One executable for macOS and Linux, MIT licensed, [source on GitHub](https://github.com/localixai/localixd).',
    film: {
      src: '/demo.cast',
      label:
        'A terminal session recorded live with asciinema. npm i -g localixd installs it. localixd harness add adds Claude Agent and then Codex from the ACP registry, each download checked. localixd harnesses lists four agents, all ready: the two just added and Gemini CLI and OpenCode, found on the machine. localixd harness check claude-acp starts the agent and opens a session: ready, 14 models. Last, a comment says how an editor or any ACP client connects: the command localixd with the argument acp.',
    },
  },
  loop: {
    title: 'Every agent you have, behind one endpoint',
    aside: 'Why localixd',
    cards: CARDS,
  },
  closing: {
    title: 'Quick start',
    aside: 'Free · MIT license',
    steps: [
      {
        title: 'Install',
        text: '`curl -fsSL https://dl.localix.ai/install.sh | sh` on macOS or Linux, or `npx localixd` with Node.',
      },
      {
        title: 'Add your agents',
        text: '`localixd harness add claude-acp`, `codex-acp`, or any agent `localixd harness available` lists. Each one drives the CLI you already signed in to.',
      },
      {
        title: 'Connect a client',
        text: 'On the same machine a client runs `localixd acp`. From a phone or a browser, link the machine with `localixd link` and keep `localixd serve` running.',
      },
    ],
    links: [
      { label: 'Read the quick start', href: `${DOCS}/quickstart.md` },
      { label: 'Source on GitHub', href: GITHUB },
    ],
  },
};

export default landing;
