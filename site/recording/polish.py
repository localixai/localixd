#!/usr/bin/env python3
"""Turns a raw take (raw.cast) into ../public/demo.cast for the landing's film player.

asciinema 3 keeps the real gaps, and the player applies no idle limit of its own, so the limit
goes into the file: every gap is capped at IDLE seconds (a download or an agent starting shows as
a short wait). It writes a clean header (no command, paths or environment), holds a moment before
each command after an output so the output can be read, marks the chapters the player shows, and
ends at the last prompt (the take's own `exit` is cut).
Usage: python3 polish.py raw.cast ../public/demo.cast (take.sh runs it)
"""
import json, sys

IDLE = 0.5
PROMPT = "~/demo $ "
# The chapter each command starts, by its place in record.exp (the second `harness add` has none).
CHAPTERS = {0: "Install", 1: "Add agents", 3: "Every agent", 4: "A real session", 5: "Any client"}
# The hold before typing each command after the first, in seconds, so the output above is read.
READ = [0.5, 0.4, 0.8, 1.2, 1.4]
END = 2.0

src, dst = sys.argv[1], sys.argv[2]
lines = open(src).read().splitlines()
term = json.loads(lines[0])["term"]
events = [json.loads(l) for l in lines[1:] if json.loads(l)[1] == "o"]
while events and "exit" in events[-1][2]:
    events.pop()
out, prompts, held = [], 0, True
for i, (gap, _, data) in enumerate(events):
    gap = 0.3 if i == 0 else min(gap, IDLE)
    if not held:  # the first keystroke of command number prompts - 1
        if prompts >= 2:
            gap = max(gap, READ[min(prompts - 2, len(READ) - 1)])
        if prompts - 1 in CHAPTERS:
            out.append([gap, "m", CHAPTERS[prompts - 1]])
            gap = 0
    held = True
    if data.endswith(PROMPT):
        prompts += 1
        held = False  # the next keystroke waits for the output to be read
    out.append([round(gap, 3), "o", data])
out.append([END, "o", ""])
with open(dst, "w") as f:
    f.write(json.dumps({"version": 3, "term": term, "title": "localixd"}) + "\n")
    f.writelines(json.dumps(e, ensure_ascii=False) + "\n" for e in out)
marks = sum(1 for e in out if e[1] == "m")
print(f"{sum(e[0] for e in out):.1f}s, {marks} chapters, {prompts} prompts")
