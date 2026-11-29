# The landing's film

`../public/demo.cast` is a real terminal session recorded with asciinema 3: real agents, a real
project, real timing with each pause cut to one second. It is never written by hand; to change it,
record again.

What it shows: `localixd harnesses`, then `acp-tour`, a small ACP client of ours
(`client.py`), on one connection to `localixd acp`. Claude Agent on `claude-acp/haiku` fixes the
failing test of `project/`; a second session is moved to Codex by picking `codex-acp/gpt-6-luna`
and runs the test; `session/list` shows both. The client's messages copy the examples in
`docs/quickstart.md` and `docs/protocol.md`, which `cargo test -p localixd-conformance --test docs`
checks against the official ACP schema.

## Record again

```sh
brew install asciinema          # 3.x; expect and python3 come with macOS
localixd harness add claude-acp && localixd harness add codex-acp   # both signed in
site/recording/take.sh          # about a minute, two cheap model calls
```

| File | What it is |
| --- | --- |
| `take.sh` | one take: the project put back in `/tmp/demo`, the recording, the polish |
| `record.exp` | what is typed, one key at a time, in `bash --norc` with the prompt `~/demo $ ` |
| `client.py` | the client on screen |
| `polish.py` | the raw take to `demo.cast`: a clean header, gaps capped at 1 s, a pause after each answer, four chapter markers, no trailing `exit` |
| `project/` | the tiny project: `total()` takes a percent discount as an amount |

## Before it ships

- Read the whole take (`asciinema play ../public/demo.cast`). The model's words and tool calls
  differ between takes; a take with a wrong or rambling answer is recorded again.
- Everything stays within 30 rows, so the first command is still on screen at the end.
- Scan for private data: `grep -nE '/Users/|/home/|@|sk-|token|[0-9a-f]{8}-[0-9a-f]{4}-' ../public/demo.cast`
  must print nothing.
