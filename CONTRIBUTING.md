# Contributing to localixd

Thank you for helping. A change that fits the project's rules goes in fastest, so here is how the
repository works.

## Before you start

- A bug: open an issue with the bug form, or send the fix with a test that failed before it.
- Anything larger than a fix: open an issue first and say the problem and the outcome you want.
  A change agreed on before it is written is not written twice.
- A security problem: never in a public issue. [SECURITY.md](SECURITY.md) says where.

## Build and check

```sh
cargo build --release -p localixd    # target/release/localixd; rustup installs the pinned toolchain
scripts/setup                        # once per clone: the git hooks run scripts/check --fast
scripts/check                        # every gate and the tests: what CI runs
```

`scripts/check` takes minutes. `scripts/check --fast` (shellcheck, fmt, clippy, the layer rules)
takes seconds on a warm build; `scripts/check --only test,deny` runs named checks; and
`cargo test -p localixd --test layers` runs one test target. The SDK in `sdk/` has its own gate,
`bun run check`, which `scripts/check` runs when bun is on PATH. [docs/development.md](docs/development.md)
has the rest: the crates, conformance, the live check and a release.

## The rules

[AGENTS.md](AGENTS.md) is the guide: the layers, what each part owns, and the rules, each with an
id and the check that holds it. A change that does not fit a rule is redesigned, never excepted in
code. Name the rule ids your change touches in the pull request.

## Sending a change

- One change a pull request, with its tests, and its line under `[Unreleased]` in
  [CHANGELOG.md](CHANGELOG.md) when a person would notice it.
- Commits in the repository's style (Conventional Commits), English only.
- The checks pass before review; a hook is never skipped.

By contributing you agree that your work is licensed under the project's licence
([LICENSE](LICENSE)).
