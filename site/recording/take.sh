#!/bin/sh
# One take of the landing's film: puts the tiny project back in /tmp/demo in its failing state,
# records the scripted shell (record.exp) with asciinema into raw.cast, then polishes it into
# ../public/demo.cast. Needs asciinema 3, expect, python3, localixd on PATH with claude-acp and
# codex-acp added and signed in. Usage: site/recording/take.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin=$(mktemp -d)
printf '#!/bin/sh\nexec python3 %s/client.py "$@"\n' "$here" > "$bin/acp-tour"
chmod +x "$bin/acp-tour"
rm -rf /tmp/demo && mkdir /tmp/demo && cp "$here/project/cart.py" "$here/project/test_cart.py" /tmp/demo/
cd /tmp/demo
# A nested agent started from inside an agent's session behaves as its child: drop those variables.
env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT -u CLAUDE_CODE_SESSION_ID -u CLAUDE_CODE_CHILD_SESSION \
  -u CLAUDE_PID -u CLAUDE_EFFORT "DEMO_PATH=$bin:$PATH" "ACP_TOUR_LOG=$here/take.log" \
  asciinema rec --headless --window-size 100x30 --idle-time-limit 1 --overwrite \
  -c "expect $here/record.exp" "$here/raw.cast"
python3 "$here/polish.py" "$here/raw.cast" "$here/../public/demo.cast"
rm -rf "$bin"
