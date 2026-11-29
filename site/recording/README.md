# The landing's film

`../public/demo.cast` is a real terminal session recorded with asciinema 3: the commands a person
types after installing, in a fresh daemon folder, with real output. Only commands anyone has
appear on screen (`npm`, `localixd`, `head`, `jq`); nothing is staged or written by hand. To change
the film, record it again.

It shows `npm i -g localixd` (into a folder of the take's own, not yours), `harness add claude-acp` and `codex-acp` (each cut to its
first line with `head -1`), `harnesses` with every agent ready, `harness check claude-acp` (cut
with `jq` to its state and model count), and a comment saying how a client connects.

## Record again

```sh
brew install asciinema          # 3.x; expect comes with macOS, jq with recent macOS or brew
site/recording/take.sh          # about a minute: two downloads and one agent start
```

The claude and codex CLIs must be installed and signed in. `take.sh` uses its own daemon folder
(`LOCALIXD_HOME` under `/tmp`, removed after the take), so the person's own agents are untouched.

| File | What it is |
| --- | --- |
| `take.sh` | one take: a fresh daemon folder, npm's package fetched off camera, the recording at 80x18, the polish |
| `record.exp` | what is typed, one key at a time, in `bash --norc` with the prompt `~/demo $ ` |
| `polish.py` | the raw take to `demo.cast`: a clean header, gaps capped at 0.5 s, a short hold before each command so the output above it is read, a chapter marker per beat, no trailing `exit` |

## Before it ships

- Read the whole take (`asciinema play ../public/demo.cast`) and keep it near 20 seconds.
- Keep it to 80 columns, so a phone shows every line whole.
- Scan for private data: `grep -nE '/Users/|/home/|/tmp|@|sk-|token|[0-9a-f]{8}-[0-9a-f]{4}-' ../public/demo.cast`
  must print nothing.
