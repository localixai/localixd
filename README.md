<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo.svg">
    <img src="assets/logo-light.svg" width="72" height="72" alt="localixd">
  </picture>
</p>

<h1 align="center">localixd</h1>

<p align="center">
  <strong>The unified interface for coding agents</strong>
</p>

<p align="center">
  localixd runs on your machine and puts all your coding agents behind one endpoint. Add Claude Code, Codex, OpenCode or any other ACP agent, and each one runs with the sign-in and plan you already have. Connect from an editor on the same machine, or from a phone or a browser anywhere, through a service you choose, over a link encrypted end to end. One small binary for macOS and Linux.
</p>

<p align="center">
  <a href="https://github.com/localixai/localixd/actions/workflows/ci.yml"><img src="https://github.com/localixai/localixd/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="https://www.npmjs.com/package/localixd"><img src="https://img.shields.io/npm/v/localixd?color=black&label=npm" alt="npm version"></a>
  <a href="https://github.com/localixai/localixd/releases/latest"><img src="https://img.shields.io/github/v/release/localixai/localixd?color=black&label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-black" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/macOS%20%C2%B7%20Linux-black" alt="macOS and Linux">
  <a href="https://buymeacoffee.com/localix"><img src="https://img.shields.io/badge/Buy%20us%20a%20coffee-black?logo=buymeacoffee&logoColor=white" alt="Buy us a coffee"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#why-localixd">Why</a> ·
  <a href="#use-it-from">Use it from</a> ·
  <a href="#documentation">Docs</a> ·
  <a href="#building-from-source">Building from source</a> ·
  <a href="https://localixd.localix.ai">localixd.localix.ai</a>
</p>

<p align="center">
  <img src="assets/diagram.svg" width="880" alt="An editor on the machine connects to localixd over ACP; a phone and a browser connect through a service over an encrypted link; behind localixd run Claude Code, Codex, OpenCode and any other ACP agent">
</p>

## Quick start

**1. Install** on macOS, Linux or Android (Termux, or a distribution under proot):

```sh
curl -fsSL https://dl.localix.ai/install.sh | sh
```

or with Node 18 or newer, the same executable from npm:

```sh
npx localixd --version   # runs it without installing
npm i -g localixd        # installs the localixd command
```

What the script checks and where it puts things: [Running localixd](https://localixd.localix.ai/docs/running#install).

**2. Your agents are ready.** When `claude`, `codex` or `amp` is on your PATH, the daemon
installs its ACP adapter itself and keeps it at the registry's version (`npm install -g`; with a
Node.js of its own in `~/.localixd/node` when you have none), telling your client each step, and
an agent that speaks ACP by itself is found where it is, also when you install it while the
daemon runs. To add another:

```sh
localixd harness available        # every agent the ACP registry lists
localixd harness add claude-acp   # one of them
```

A client can do the same, and sign a harness in, without a terminal: see the
[protocol](site/content/docs/protocol.md#signing-a-harness-in). Sign-in is ACP's own, the same for
every agent and every client: an agent that signs in in a terminal lists the command to run on
this machine, and one with no browser of its own (on a server, in a container) asks the client
for a link to open and a code to type. It can also add any ACP agent by
its command, one the registry does not list, which the daemon writes into your
`~/.localixd/harnesses.toml` with your comments kept, and take it away again.

Each adapter drives the CLI you already installed and signed in to (`claude`, `codex`).
`localixd harness check claude-acp` starts it once and makes a session to show it works.

**3. Connect a client.** On the same machine, give any ACP client that takes an agent command the
command `localixd` and the arguments `["acp"]`. The first one starts the daemon (`localixd serve`)
in the background, and every editor window and script after it shares that one: the same
sessions, the same agent processes, and a turn that goes on when the window that started it
closes. Each agent is asked once, before any chat, what it offers (its models, modes and
commands), so a client's model menu lists every agent's models from the start. A chat enters the
session list at its first message: one opened and left empty shows up in nobody's history. An
agent's process
starts as a client opens a new chat in it and stops after ten minutes nobody uses it
(`[harnesses] idle_minutes` in `daemon.toml`). `localixd stop` ends the daemon; an
update ends it once no turn is running, and the next client starts the new version. To reach the machine from a phone or a browser, link it to a service with
the code the service shows when you add a machine, and keep `serve` running:

```sh
localixd link XXXX-XXXX-XXXX --service https://remote.example.com
tmux new -d -s localixd localixd serve
```

## Why localixd

- **One endpoint for every agent.** A client connects to one ACP agent and works with all of
  yours. Adding an agent never changes the client, which learns only a name and an icon to show.
- **Your machine, your sign-ins.** The agents run as you, with the logins and plans you already
  pay for. Sessions stay where each agent keeps them, and the daemon stores no conversation.
- **Any device, encrypted end to end.** A phone or a browser reaches the machine through a relay
  that carries bytes it cannot read. The daemon dials out to the service, so the machine needs no
  open port for it.
- **Access per device.** Each device has a grant of its own: the folders and agents it may see,
  what it may do and what it must ask for. A grant is read on every call, and a revoked device
  loses its connections at once.
- **One small binary.** A single Rust executable with nothing else to install, and it stays quiet
  at rest.

## Use it from

| From                             | How                                                                                            | Read                                                                                  |
| -------------------------------- | ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| an editor or any ACP client here | `localixd acp` speaks ACP on stdin and stdout, through the one `serve`, started when none runs | [Running](https://localixd.localix.ai/docs/running#running-it)                                                 |
| a phone or a browser, anywhere   | `localixd link` pairs the machine with a service once; `localixd serve` keeps the link open    | [Link](https://localixd.localix.ai/docs/link#commands), [Devices](https://localixd.localix.ai/docs/devices)                             |
| a program on your network        | `localixd serve --listen 0.0.0.0:7787 --allow 192.168.1.0/24 --insecure`: a TCP port for the addresses you name (tokens in plain `ws://` until the encrypted password login comes) | [Running](https://localixd.localix.ai/docs/running#where-serve-listens) |
| your own client or relay service | ACP v2 or v1 with the `_ai.localix/*` extension; a service relays sealed frames it cannot open | [Quick start](https://localixd.localix.ai/docs/quickstart), [Protocol](https://localixd.localix.ai/docs/protocol), [Link](https://localixd.localix.ai/docs/link) |
| a client in TypeScript           | `@localix-ai/localixd-sdk`: the protocol typed and checked, over stdio, the socket or your own transport | [SDK](https://localixd.localix.ai/docs/sdk), [sdk/README.md](sdk/README.md) |

Clients and agents may each speak ACP v2 or v1, on a connection of their own; the daemon
translates between them ([ACP versions](https://localixd.localix.ai/docs/versions)); a v1 client that
advertises `ai.localix/terminals` also gets a command's output, and one that advertises
`ai.localix/state` what still runs in a session after its turn (commands, watchers, subagents),
which v1 has no update for. Besides sessions, a client can read
and write the machine's files (a write takes text or any bytes, so a phone can put a file it
picked where an agent reads it) and git and each agent's plan usage through the daemon's own methods: what
the agent says in its stream or answers from its own program (Claude Code and Codex out of the
box), kept across restarts; the daemon never reads a credential to learn it.

### A client in TypeScript

`@localix-ai/localixd-sdk` (in [`sdk/`](sdk/README.md)) is the daemon's client for TypeScript,
for an editor extension, a web app behind a relay or a script. Its types, method tables and
decoders are generated from the same two schemas the daemon is held to, ACP v2's and
`ai.localix.schema.json`, so a client keeps no copy of the contract. Every message that arrives
is checked against them before your code sees it:

```ts
import { connect } from '@localix-ai/localixd-sdk'
import { stdioTransport } from '@localix-ai/localixd-sdk/node'

const conn = await connect({
  transport: stdioTransport(), // starts `localixd acp`
  client: { name: 'my-client', version: '1.0.0' },
  handlers: { 'session/request_permission': askThePerson },
})
const { sessions } = await conn.acp.request('session/list')
const machine = await conn.localix?.request('_ai.localix/machine/info')
```

`conn.localix` is `null` when the other side is an ACP agent without the extension. The SDK's
version is the daemon's: `npm install @localix-ai/localixd-sdk` takes the one for the daemon you
run.

## Documentation

| Page                                  | What it holds                                                                                      |
| ------------------------------------- | -------------------------------------------------------------------------------------------------- |
| [Quick start](https://localixd.localix.ai/docs/quickstart)     | a client in 25 lines with its stdio transcript, the minimum relay service, your own harness        |
| [Running localixd](https://localixd.localix.ai/docs/running)   | what `install.sh` checks, `serve`, `acp` and `stop`, the daemon's folder and files, the log, every command |
| [Harnesses](https://localixd.localix.ai/docs/harnesses)        | adding agents, every key of `harnesses.toml`, usage `limits`, what the daemon asks of an agent     |
| [Devices and access](https://localixd.localix.ai/docs/devices) | which device a connection is, `access.toml`, pairing and revoking devices                          |
| [Client protocol](https://localixd.localix.ai/docs/protocol)   | connecting, sessions, grants, every `_ai.localix/*` method and `ai.localix/*` key, the schema's form |
| [TypeScript SDK](https://localixd.localix.ai/docs/sdk)         | connecting from TypeScript, the transports, what the SDK checks; every option in `sdk/README.md`   |
| [ACP versions](https://localixd.localix.ai/docs/versions)      | how v1 and v2 map onto each other, method by method, and what a v1 party loses                     |
| [Link protocol](https://localixd.localix.ai/docs/link)         | a service that relays browsers: pairing, sockets, the spare, Noise, frames, close codes            |
| [Development](docs/development.md)    | the crates and their layers, the checks, conformance, the live check, a release                    |

[`llms.txt`](llms.txt) is the same in one file for an agent. Every JSON and TOML example in
the docs is checked against the official ACP schema of its version, `ai.localix.schema.json` or the
daemon's own configuration reader by `cargo test -p localixd-conformance --test docs`.

## Building from source

The toolchain is the one `rust-toolchain.toml` pins; rustup installs it on the first build.

```sh
cargo build --release -p localixd    # target/release/localixd
cargo run -- <command>               # from the checkout
scripts/setup                        # once per clone: the git hooks run scripts/check --fast
```

## Support

localixd is free and made by a small lab without investors. If it saves you time, you can [buy us a coffee](https://buymeacoffee.com/localix).

## Contributing

Start with [AGENTS.md](AGENTS.md): the layers, the security rules and the checks, each with its id.
`scripts/check` is the one entry point for hand, hooks and CI; [Development](docs/development.md)
says what it runs and how a release is made. Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## License

MIT, [LICENSE](LICENSE). The licences of the code the executable links are in
`THIRD_PARTY_NOTICES.txt` and printed by `localixd licenses`. Made by
[Localix Lab](https://localix.ai).
