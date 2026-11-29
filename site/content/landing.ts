import type { Block, Card, LandingContent, Media, Tone } from '@/shared/config';

// The landing's words, taken from the repository's README. Every figure is a result file's in
// ../benches/results/ (AGENTS.md D8), and each card that quotes one links to that file. The
// hero's initialize answer is what localixd 0.1.0 printed to `localixd acp --embedded` with no
// agent added (2026-11-29), cut to the fields shown; the requests are the shapes docs/protocol.md gives.
const GITHUB = 'https://github.com/localixai/localixd';
const BLOB = `${GITHUB}/blob/main`;
const DOCS = `${BLOB}/docs`;

const shell = (text: string): Block => ({ lang: 'shell', text });
const json = (text: string): Block => ({ lang: 'json', text });
const out = (text: string, tone: Tone = 'dim'): Block => ({ out: text, tone });
const terminal = (blocks: Block[], label?: string): Media => (label ? { kind: 'terminal', blocks, label } : { kind: 'terminal', blocks });

const CARDS: Card[] = [
  {
    tag: 'Why',
    title: 'One protocol for every agent',
    text: 'A client connects to one ACP agent and works with all of yours. Every agent you add answers through the same endpoint, and adding one never changes the client: it learns a name and an icon to show.',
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
    text: 'The agents run as you, on your machine, with the logins and plans you already pay for. Sessions stay where each agent keeps them. The daemon stores which of its ids stands for which agent session, the titles you gave and each agent\'s last options and sign-in methods, and no conversation.',
    links: [{ label: 'Quick start', href: `${DOCS}/quickstart.md` }],
  },
  {
    tag: 'Why',
    title: 'Any device, encrypted end to end',
    text: 'A phone or a browser reaches the machine through a relay that carries only bytes it cannot read. The daemon dials out to the service you name, so the machine needs no open port for it.',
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
    text: 'One small Rust executable for macOS and Linux, with nothing else to install. At rest it does nothing: no timers, no polling.',
  },
  {
    tag: 'Docs',
    title: 'The documentation',
    text: 'It lives in the repository next to the code: the quick start, the protocol a client speaks and our extension to it, the agents and how to add one, and the link to a service with its encryption. `llms.txt` is the same for a model.',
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
    under: 'One executable for macOS and Linux · MIT · Not released yet: until the first release, [build it from source](https://github.com/localixai/localixd#building-from-source).',
    panel: {
      label: 'An ACP client and localixd: the client initializes, localixd answers as one agent, and the client starts a session in the agent it names',
      blocks: [
        shell('$ localixd acp'),
        out('# the client says hello'),
        json('{ "method": "initialize",\n  "params": { "protocolVersion": 2, "capabilities": {},\n              "info": { "name": "my-editor", "version": "1" } } }'),
        out('# one agent answers, whatever stands behind it'),
        json('{ "result": { "protocolVersion": 2,\n    "info": { "name": "localixd", "title": "Localix",\n              "version": "0.1.0" } } }'),
        out('# a session in the agent the client names'),
        json('{ "method": "session/new",\n  "params": { "cwd": "/home/me/app", "mcpServers": [],\n              "_meta": { "ai.localix/harness": "codex-acp" } } }'),
      ],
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
        text: '`curl -fsSL https://dl.localix.ai/install.sh | sh` on macOS or Linux. Until the first release, build it from source.',
      },
      {
        title: 'Add your agents',
        text: '`localixd harness add claude-acp`, `codex-acp`, or any agent `localixd harness available` lists. Each drives the CLI you already signed in to.',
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
