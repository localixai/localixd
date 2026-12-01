# Development

How the daemon is put together, the checks a change passes, the live check against real agents,
and how a release is made. The rules every change follows, by id, are in
[`AGENTS.md`](../AGENTS.md); building from source is in the
[README](../README.md#building-from-source).

## How it is built

```text
crates/
  contracts    0  ACP v2 (the official schema crate), the `_ai.localix/*` contract, ids, ports
  core         1  the sans-IO core: sessions, streams, the index and list, asks, access, due moments
  link         1  the link to a service as a state machine: dials, backoff, silence, spares
  e2e          1  Noise IK and XXpsk3, sealed frames, pairing codes, fingerprints
  files        1  paths kept inside a root, search ranking, watch folding, session-file lines
  git          1  what to ask git and what its answers mean
  registry     1  the ACP registry: entries, what each becomes here, detection over a snapshot
  harness      1  a harness definition as data, and the checks every one is held to
  config       1  harnesses.toml, access.toml, daemon.toml and the rest, parsed and merged
  acp1         1  ACP v1 spoken for the core's v2, per connection: a v1 client's, a v1 harness's
  acp          2  the ACP SDK's seam: a client's connection served, a harness's driven, raw
  transport    2  the Unix socket, the loopback port, stdio and the link out, as lines
  store        2  SQLite
  fs           2  bounded reads, private atomic writes, FSEvents and inotify watches on one hub
  process      2  harness process groups, git and version probes with deadlines
  http         2  pairing, the registry and npm packages over HTTPS
  localixd     3  the command line, the shell that drives the core, the assembly
  testkit      -  deterministic simulation and fakes (tests only)
  conformance  -  black-box runs of the daemon, and the live check `live` (tests and by hand)
benches/        criterion budgets for every crate (V7), and `compare` (V8)
fuzz/           cargo-fuzz targets, a workspace of its own (V5, nightly); `scripts/fuzz [SECONDS]`
sdk/            `@localix-ai/localixd-sdk`, the TypeScript client, generated from the two schemas (D3)
```

The number is the layer (`AGENTS.md`, R1-R5): dependencies point inward only, the pure layers do
no I/O, and `crates/localixd/tests/layers.rs` checks both on every manifest and source. The core
is one state machine, `Core::on(now, input)`: given what happened and when, it returns what to do
as effects in order (`crates/core/README.md`). The shell (`crates/localixd/src/shell.rs`) is the
one task that owns it: it takes inputs from a bounded mailbox, arms one timer for the moment
`Core::next_due` names, and hands each effect to the adapters. Each connection's frames pass its
wire there (`crates/localixd/src/versions.rs`): the ACP version it negotiated, and for v1 the
translator, so the core sees v2 alone.

## Checks

```sh
scripts/check          # shellcheck, fmt, clippy, the layer rules, every test, every bench once,
                       # cargo deny, the notices, the install test, the SDK (bun on PATH)
scripts/check --fast   # shellcheck, fmt, clippy, the layer rules
scripts/check --only install,deny
```

CI (`.github/workflows/ci.yml`) runs `scripts/check` on Linux and macOS with the pinned
toolchain, cargo-deny 0.22.2, cargo-about 0.9.3 and shellcheck 0.11.0, and scans the history for
secrets. Here, `scripts/notices` takes cargo-about 0.9.3 from PATH, else installs it once into
`target/tools`; `scripts/check` takes cargo-deny, shellcheck and bun from PATH. CI has no bun
yet, so its `scripts/check` fails at `sdk` until `ci.yml` installs it (`AGENTS.md`, "Checks").

`scripts/setup` installs the git hooks once per clone; they run `scripts/check --fast`. Every
check by name, and the single test targets worth running alone, are in `AGENTS.md`, "Checks".

## The contract and conformance

The wire the daemon speaks is held by three files: the official ACP v2 schema
(`crates/contracts/schema/acp-sdk/schema.unstable.json`), the stable v1 schema
(`crates/contracts/schema/acp-sdk/v1.schema.json`) and the extension's own,
`crates/contracts/tests/fixtures/ai.localix.schema.json`. The conformance cases
(`crates/localixd/tests/conformance.rs`) drive the daemon as a client does, check every message
against the schema of its connection's version and compare the whole conversation with its
recorded trace in `crates/localixd/tests/conformance/traces/` (V3 in `AGENTS.md`).

The extension's schema has the form of ACP's own (`crates/contracts/tests/fixtures/README.md`),
so the SDK's `src/generated/` is generated from the two v2 files together (`bun run gen` in
`sdk/`, D3). A change to either schema regenerates it in the same change; `check:generated`
fails otherwise. The SDK's tests read every message the daemon sent in the v2 traces through its
decoders, so a trace that changes is checked against the client too.

Every fenced `json`, `jsonl` and `toml` example in the docs (`site/content/docs/` and `docs/`) names in its info string what it is
(`json acp-v2`, `jsonl acp-v1`, `json localix <shape>`, `json link <shape>`,
`json interop <pointer>`, `toml harnesses`, `toml daemon`, `toml access`) and is checked as that by
`cargo test -p localixd-conformance --test docs`. An example that does not hold fails the test.

## The live check

`live` runs the daemon with a person's own harnesses the way a client does, and says what it saw
on the wire. Per harness, on a daemon of its own: `initialize`, `session/new` naming the harness,
the model chosen by value (a select whose options may be grouped), the thought level set to its
first value when there is one, a reply prompt, a prompt to create `hello.txt` with each permission
answered by its allow-once option, the file checked, `session/list` of the work folder,
`_ai.localix/usage/list`, `session/close` and `session/resume`. Every request is a typed value of
the ACP v2 SDK or of `crates/contracts`, every answer is parsed into its type, and every message,
both ways, is checked against the official v2 schema by its method's type and against
`ai.localix.schema.json`; a mismatch or a parse failure is a finding with its message, never a
stop. It measures each step, the first chunk and end of each turn, and the resident memory of the
daemon and of the harness processes it started, idle, after the session and after the turns.

```sh
cargo build -p localixd -p localixd-conformance --bins
target/debug/live --home ~/.localixd --work ~/scratch \
  --harness claude-acp=<model value> --harness codex-acp=<model value>
```

`live --only list --home <folder>` is the cheap run for the session list: `initialize`,
`_ai.localix/harnesses/list`, one `session/list`, a wait of at most 30 s until
`_ai.localix/sessions/pending` names nothing still read, and a second list that must name nothing
pending. It starts the harnesses to read their lists but sends no prompt, so it spends no plan;
it prints what it saw (the harnesses' states, what was pending, the reads that failed, the
findings) as JSON and writes no file. `LOCALIXD_LOG=debug` shows the daemon's log on stderr.

`--acp 1`, with either run, makes the client a stable ACP v1 one: it initializes with the v1 SDK's
types, holds every message to `v1.schema.json`, and takes a prompt's `{stopReason}` answer as the
end of its turn; the default is 2.

`--harness` repeats; `--out` changes where results go (`benches/results/` by default) and
`--daemon` which `localixd` runs (the one beside `live`, else PATH's). It writes
`<stamp>-live.json` and `<stamp>-live.md` (machine, versions, models, the table, the findings;
each harness's name and version as `_ai.localix/harnesses/list` tells them once it runs, its
version found by a version call or else the one it gave in its own `initialize`)
and exits 0 with no findings, 1 with findings. A run costs the harnesses' own usage, so it is run
by hand, never by `scripts/check`; `crates/localixd/tests/live.rs` runs the same scenario on the
test kit's fake agent and finds nothing.

## Release

A release is made from the tag `v<version>`, which must be `Cargo.toml`'s `[workspace.package]`
version, and `CHANGELOG.md` must have a `## [<version>]` section with notes
(`scripts/release-notes <version>` prints it). It has two halves: macOS on a Mac, the rest in CI.
Push the tag's commit to main and let CI pass on it, push the tag, then on an Apple silicon Mac
with the lab's secrets beside the checkout:

```sh
scripts/release-darwin <version>
```

There is no dry run: a release runs once, for real, and proves nothing twice. The script refuses a
commit that has not passed `ci.yml` (the whole gate, on Linux), then at once starts
`.github/workflows/release.yml` from the tag, so the two Linux executables build on CI (each on
its own runner, dependencies cached) while the Mac works. From a fresh worktree of the tag it runs
macOS's part of the gate (`scripts/check --only clippy,test`: the code built for macOS and the
tests that reach its system, FSEvents and `ps`), builds both macOS executables side by side, signs
and notarizes them, installs them with `install.sh` from a `file://` mirror signed with the
release key, and only then puts them on the draft GitHub release `v<version>`, where the workflow's
`darwin` job waits for them. The workflow signs and installs, then publishes in four places; the
script waits for it and installs the published release on the Mac from dl.localix.ai and from npm.
If the Mac's half fails, it cancels the workflow and nothing is published. The tag alone starts
nothing. About 15 minutes from start to published, most of it the fat LTO of the four builds and
the notarization.

- https://dl.localix.ai (the R2 bucket `localixd-releases`): `localixd/<version>/` first, then
  `install.sh` at the root and `localixd/latest`. This is where `install.sh` reads from. A version
  already released is never replaced.
- A build attestation for every file the workflow made (`actions/attest-build-provenance`): a
  signed statement, kept by GitHub, of the workflow run and the commit that built it. The macOS
  executables have none: a Mac built them, and their Developer ID signature and notarization say
  who; `SHA256SUMS`, which the workflow signs, covers them.
- The GitHub release `v<version>`, the draft published, with the version's `CHANGELOG.md` section
  as its notes and the files of the table below and `install.sh` attached.

- npm, once the bucket holds the version, beside the attestation and the GitHub release
  (`.github/workflows/npm.yml`): the platform packages
  `@localix-ai/localixd-<os>-<arch>`, each holding one executable as it was signed, then
  `localixd`, the launcher that takes them as optional dependencies at the same version, then the
  client SDK `@localix-ai/localixd-sdk`, built from `sdk/` of the ref the run publishes from when
  its version is the release's. Each is published with provenance (`npm publish --provenance`).
  A version npm has already is left alone.

GitHub attests in a private repository only on Enterprise Cloud, so while the repository is
private the attestation is skipped and the release goes out signed but not attested.

Run by hand with `publish` false, the workflow publishes nothing: every build, the signing and the
install test run, the release is left in the run's `release` artifact for seven days, and the
draft stays a draft. The upload, the attestation and the GitHub release are three jobs
(`publish`, `attest`, `github`) that run only with `publish` true from the tag `v<version>`, each
after the one before has passed; npm publishes once `publish` has. They are the only jobs given the Cloudflare secrets, the
right to attest and the right to publish the release; `darwin`, which reads the draft, may write
releases too, since GitHub shows a draft to no token that may not. The `npm` job runs on a dry run
too, but only packs the npm packages and installs them on Linux (`scripts/npm-pack`,
`scripts/npm-smoke`; the tarballs stay in the run's `npm` artifact). Its publishing job is the
only one that sees `NPM_TOKEN`. Every job runs on Linux, so a release never waits for a macOS
runner.

A version already at dl.localix.ai reaches npm without a new release: `npm.yml` run by hand
downloads it, checks its signature and sums, packs, installs and, with `publish` true from main or
the version's tag, publishes. On a machine, the same with the release's files in a folder:

```sh
gh workflow run npm.yml --ref main -f version=0.1.0 -f publish=true
scripts/npm-pack 0.1.0 <release-folder> <out> && scripts/npm-smoke 0.1.0 <out>
```

| File                                | What                                                                                    |
| ----------------------------------- | --------------------------------------------------------------------------------------- |
| `localixd-<version>-<os>-<arch>.gz` | the executable, `gzip -n`, for `darwin-arm64`, `darwin-x64`, `linux-arm64`, `linux-x64` |
| `THIRD_PARTY_NOTICES.txt`           | the licence of every crate the executable links                                         |
| `SHA256SUMS`, `SHA256SUMS.sig`      | every file's SHA-256, signed with the release key                                       |

The macOS executables are built on Apple silicon (x64 cross-compiled), signed with the Developer
ID with the hardened runtime, and notarized, by `scripts/release-darwin`; a bare executable holds
no stapled ticket, so Gatekeeper checks the notarization online. The Linux ones are linked
statically against musl, cross-compiled with cargo-zigbuild, so one file runs on any Linux. Each
build runs the executable its machine can before any secret is used. `SHA256SUMS` is signed with
`ssh-keygen -Y sign` (namespace `localixd-release`) only by the key whose public half is
`install.sh`'s `RELEASE_KEY`, and verified before it is kept. `install.sh` installs the release
from a local mirror on the Mac (`scripts/release-darwin`), on Linux x64 and arm64, and on Alpine
x64 and arm64.

A downloaded release is checked the way `install.sh` checks it: the signature of `SHA256SUMS`
against the release key, then each file against `SHA256SUMS`. A Linux file's build attestation is
checked with the GitHub CLI.

```sh
key="$(sed -n 's/^RELEASE_KEY="\(.*\)"$/\1/p' install.sh)"
printf 'localixd-release namespaces="localixd-release" %s\n' "$key" > signers
ssh-keygen -Y verify -f signers -I localixd-release -n localixd-release \
  -s SHA256SUMS.sig < SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS   # macOS: shasum -a 256 --check --ignore-missing
gh attestation verify localixd-0.1.0-linux-x64.gz --repo localixai/localixd
```

`THIRD_PARTY_NOTICES.txt` is written from the cargo graph by cargo-about 0.9.3 (`about.toml`, the
template `notices.tpl`) with `scripts/notices`: the `localixd` crate's dependencies for all four
targets, build and dev dependencies left out. The licences it may name are `deny.toml`'s
`[licenses] allow`, which `about.toml`'s `accepted` must repeat. A change to the dependencies runs
`scripts/notices` and commits the file with it.
