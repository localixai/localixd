#!/usr/bin/env python3
"""Turns a raw take (demo.raw.cast) into demo.cast for the landing's film player.

asciinema 3 keeps the real gaps and only notes the idle limit in its header; the player applies
no limit, so the limit goes into the file: every gap is capped at IDLE seconds. It writes a clean
header (no command, paths or environment), adds a pause to read each answer, marks the chapters
the player shows, and ends at the last prompt (the take's own `exit` is cut).
Usage: python3 polish.py raw.cast ../public/demo.cast (take.sh runs it)
"""
import json, sys

IDLE = 1.0
# (text that starts the chapter, its label), in the order they appear.
CHAPTERS = [("localixd harnesses", "Every agent"), ("· claude-acp/", "Claude fixes it"),
            ("· codex-acp/", "Codex checks it"), ("session/list", "One list")]
# Pauses before the text that follows an answer, so the answer can be read; taken in order.
READ = [("\x1b[1mCodex", 2.5), ("\x1b[1msession/list", 2.0), ("~/demo $ ", 3.5)]

src, dst = sys.argv[1], sys.argv[2]
lines = open(src).read().splitlines()
term = json.loads(lines[0])["term"]
events = [json.loads(l) for l in lines[1:] if json.loads(l)[1] == "o"]
while events and "exit" in events[-1][2]:
    events.pop()
out, tail, chapter, read = [], "", 0, 0
for i, (gap, _, data) in enumerate(events):
    pause = 0
    if read < len(READ) and READ[read][0] in data:
        pause, read = READ[read][1], read + 1
    out.append([round(0.3 if i == 0 else max(min(gap, IDLE), pause), 3), "o", data])
    tail = (tail + data)[-300:]
    if chapter < len(CHAPTERS) and CHAPTERS[chapter][0] in tail:
        out.insert(len(out) - 1, [0, "m", CHAPTERS[chapter][1]])
        chapter += 1
out.append([3.0, "o", ""])
with open(dst, "w") as f:
    f.write(json.dumps({"version": 3, "term": term, "title": "localixd"}) + "\n")
    f.writelines(json.dumps(e, ensure_ascii=False) + "\n" for e in out)
print(f"{sum(e[0] for e in out):.1f}s, {chapter} chapters, {read} read pauses")
