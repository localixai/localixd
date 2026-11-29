#!/usr/bin/env python3
"""acp-tour: a small ACP v2 client of localixd, for the landing's recording.

It starts `localixd acp` once and, on that one connection: lists the agents and the model select,
opens a session on one model and prompts it, opens a second session moved to another agent by
picking that agent's model, and lists the sessions of the folder. Every message is shaped as the
examples in localixd's docs/quickstart.md and docs/protocol.md, which a test checks against the
official ACP schema. Usage: acp-tour <model> <prompt> <model> <prompt>
"""
import json, os, re, subprocess, sys
from typing import Any, Dict, List, TypedDict

DIM, BOLD, OFF = "\033[2m", "\033[1m", "\033[0m"

class TextBlock(TypedDict):  # ACP content block, as in session/prompt
    type: str
    text: str

class SetModel(TypedDict):  # session/set_config_option params (protocol.md, "The model select")
    sessionId: str
    configId: str
    type: str
    value: str

# The daemon's own log (stderr) goes to a file, as an editor keeps it out of its window.
log = open(os.environ.get("ACP_TOUR_LOG", os.devnull), "a")
agent = subprocess.Popen(["localixd", "acp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=log, text=True)
cwd = os.getcwd()
next_id = 0
tools: Dict[str, str] = {}  # each tool call's latest title, by its id
CODE = "\033[36m"
WIDTH = 98  # the recording is 100 columns; answers wrap before the edge, under their speaker
# The answer's state: the column printed to, inside `code` or not, the word not yet printed.
text: Dict[str, Any] = {"col": 0, "code": False, "word": "", "wlen": 0}

def write(message: Dict[str, Any]) -> None:
    agent.stdin.write(json.dumps(message) + "\n")
    agent.stdin.flush()

def emit(out: str) -> None:
    print(out, end="", flush=True)

def flush_word() -> None:
    """Prints the word held back, on a new indented line when it would pass WIDTH."""
    if not text["word"]:
        return
    if text["col"] == 0 or text["col"] + text["wlen"] > WIDTH:
        emit(("\n" if text["col"] else "") + "  ")
        text["col"] = 2
    emit(text["word"])
    text["col"] += text["wlen"]
    text["word"], text["wlen"] = "", 0

def end_line() -> None:
    flush_word()
    if text["col"]:
        emit("\n")
        text["col"] = 0

def say(chunk: str) -> None:
    """Streams the agent's text a word at a time, wrapped and indented under its speaker, with
    `inline code` coloured (a backtick toggles it)."""
    for ch in chunk:
        if ch == "`":
            text["code"] = not text["code"]
            text["word"] += CODE if text["code"] else OFF
        elif ch == "\n":
            end_line()
        elif ch == " ":
            flush_word()
            if text["col"] > 2:
                emit(" ")
                text["col"] += 1
        else:
            text["word"] += ch
            text["wlen"] += 1

def short(title: str) -> str:
    """A tool call's title as one clean line: its first command, without a leading `cd`, a
    heredoc's body or this folder's path, at most 70 columns."""
    line = title.splitlines()[0] if title else ""
    line = re.sub(r"^cd \S+ && ", "", line.replace(cwd + "/", ""))
    line = re.split(r" && | ?; | \| | ?<<", line)[0].replace(" 2>&1", "").strip()
    return line if len(line) <= 70 else line[:69] + "…"

def show(update: Dict[str, Any]) -> None:
    """Prints what a turn says: the agent's text as it streams, each tool call once."""
    kind = update.get("sessionUpdate")
    if kind == "agent_message_chunk":
        say(update["content"].get("text", ""))
    elif kind in ("tool_call", "tool_call_update"):
        # A title grows as the call is understood ("Terminal", then its command): print the
        # call once it ends, with its last title and whether it worked.
        tid = update["toolCallId"]
        tools[tid] = update.get("title") or tools.get(tid, "")
        if update.get("status") in ("completed", "failed"):
            end_line()
            mark = "✓" if update["status"] == "completed" else "✗"
            print(f"{DIM}  {mark} {short(tools[tid])}{OFF}", flush=True)

def call(method: str, params: Dict[str, Any], until_idle: bool = False) -> Any:
    """Sends one request and reads until its answer (or, for a prompt, until the turn is idle),
    allowing each permission once, as the quickstart's client does."""
    global next_id
    next_id += 1
    write({"jsonrpc": "2.0", "id": next_id, "method": method, "params": params})
    while True:
        message = json.loads(agent.stdout.readline())
        if message.get("method") == "session/request_permission":
            allow = next(o for o in message["params"]["options"] if o["kind"] == "allow_once")
            write({"jsonrpc": "2.0", "id": message["id"],
                   "result": {"outcome": {"outcome": "selected", "optionId": allow["optionId"]}}})
        update = message.get("params", {}).get("update", {})
        show(update)
        if message.get("id") == next_id and "method" not in message:
            if "error" in message:
                sys.exit(f"{method}: {message['error']}")
            if not until_idle:
                return message["result"]
        if until_idle and update.get("sessionUpdate") == "state_update" \
                and update["state"] == "idle":
            return update

def model_select(options: List[Dict[str, Any]]) -> Dict[str, Any]:
    return next(o for o in options if o["configId"] == "model")

def session(model: str, prompt: str) -> None:
    """One session: made in the default agent, set to `model` (which moves it to that model's
    agent when another agent offers it), then one prompt."""
    made = call("session/new", {"cwd": cwd, "mcpServers": []})
    sid, first = made["sessionId"], made["_meta"]["ai.localix/harness"]
    params: SetModel = {"sessionId": sid, "configId": "model", "type": "id", "value": model}
    answer = call("session/set_config_option", params)
    group = next(g for g in model_select(answer["configOptions"])["options"]
                 if any(o["value"] == model for o in g["options"]))
    moved = f" · moved from {first['name']} by the model" if first["id"] != group["groupId"] else ""
    print(f"{BOLD}{group['name']}{OFF} {DIM}· {model} · session {sid[:8]}{moved}{OFF}")
    print(f"{DIM}  you ›{OFF} {prompt}")
    block: TextBlock = {"type": "text", "text": prompt}
    call("session/prompt", {"sessionId": sid, "prompt": [block]}, until_idle=True)
    end_line()

def main(argv: List[str]) -> None:
    init = call("initialize", {"protocolVersion": 2, "info": {"name": "acp-tour", "version": "1"},
                               "capabilities": {"_meta": {"ai.localix/protocol": 4}}})
    daemon = init["_meta"]["ai.localix/daemon"]
    ready = [h["name"] for h in daemon["harnesses"] if h["state"] == "ready"]
    print(f"\n{BOLD}{init['info']['name']} {daemon['version']}{OFF} {DIM}· ACP "
          f"v{init['protocolVersion']} · one endpoint, {len(ready)} agents ready{OFF}")
    select = model_select(call("session/options", {"cwd": cwd})["configOptions"])
    counts = " · ".join(f"{g['name']} {len(g['options'])}" for g in select["options"])
    print(f"{DIM}  one model select:{OFF} {counts}")
    for model, prompt in zip(argv[0::2], argv[1::2]):
        session(model, prompt)
    listed = call("session/list", {"cwd": cwd})["sessions"]
    print(f"{BOLD}session/list{OFF} {DIM}· {len(listed)} sessions, one daemon{OFF}")
    for s in listed:
        meta = s["_meta"]
        print(f"  {s['sessionId'][:8]}  {meta['ai.localix/harness']['name']:<14}"
              f"{meta['ai.localix/turn']['state']:<6}{DIM}{(s.get('title') or '')[:60]}{OFF}")
    agent.stdin.close()
    agent.wait()

if __name__ == "__main__":
    main(sys.argv[1:])
