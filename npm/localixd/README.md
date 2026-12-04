# localixd

localixd runs on your machine and puts your coding agents behind one ACP endpoint. Add Claude
Code, Codex, OpenCode or any other ACP agent, and each one runs with the sign-in and plan you
already have. Connect from an editor on the same machine, or from a phone or a browser through a
service you choose, over a link encrypted end to end.

```sh
npx localixd --version
npm i -g localixd
localixd harness add claude-acp
localixd serve
```

The package runs the release's own executable for macOS, Linux or Android on arm64 or x64 (on
Android, the Linux one: it is static). npm installs it from the one platform package that fits
(`@localix-ai/localixd-<os>-<arch>`), and no install script runs. Leaving out optional dependencies (`--omit=optional`) leaves the executable out too.

The same release installs without Node:

```sh
curl -fsSL https://dl.localix.ai/install.sh | sh
```

Documentation: https://github.com/localixai/localixd
