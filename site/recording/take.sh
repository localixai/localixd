#!/bin/sh
# One take of the landing's film: a fresh daemon folder (so `harness add` really adds), the
# scripted shell (record.exp) recorded with asciinema into raw.cast, then polished into
# ../public/demo.cast. Needs asciinema 3, expect, jq, Node, and the claude and codex CLIs signed
# in. Usage: site/recording/take.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
export LOCALIXD_HOME=/tmp/localixd-demo-home
export DEMO_PREFIX=/tmp/localixd-demo-npm   # where the take's `npm i -g` installs, not your own
rm -rf "$LOCALIXD_HOME" "$DEMO_PREFIX" /tmp/demo && mkdir /tmp/demo
cd /tmp/demo
npm cache add localixd@latest > /dev/null 2>&1   # off camera: npm fetches the package once
asciinema rec --headless --window-size 80x16 --overwrite -c "expect $here/record.exp" "$here/raw.cast"
python3 "$here/polish.py" "$here/raw.cast" "$here/../public/demo.cast"
rm -rf "$LOCALIXD_HOME" "$DEMO_PREFIX"
