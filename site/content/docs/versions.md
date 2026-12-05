# ACP versions

The daemon speaks ACP v2 and v1, one version per connection, both toward clients and toward
harnesses. This page is the whole mapping between the two: what the translator does with each
method, update, capability and error, and what a v1 party cannot get. How a client asks for its
version is in [protocol.md](protocol.md#initialize-and-the-version); how a v1 harness runs, in
[harnesses.md](harnesses.md#v1-harnesses). The rule itself is D3 in `AGENTS.md`.

## How a version is chosen

A client that asks for version 1 gets version 1, and its connection goes through the translator
(`crates/acp1`). A client that asks for 2 or more gets 2. The daemon asks every harness for 2. A
harness that answers 1 is driven through the translator, and one that answers any other version
reads `unsupported`.

The core keeps one model, v2. The translator sits at the edge, one per connection. It never sends
a v1 party a message v1's schema rejects. It never drops a request without an answer: what v1
cannot say is answered `-32601` (a method the other side does not have or did not advertise) or
`-32602` (params it cannot say). A notification it cannot say is dropped, and the drop is logged
at debug as `acp1.lost`, with names only. `_meta` passes as it is. Our `_ai.localix/*` methods and
notifications pass both ways unchanged: they are our own contract and stay v2-shaped.

The extension (`_ai.localix/*` methods and notifications, `ai.localix/*` keys) is advertised in
each version's own place, `capabilities._meta` in v2 and `clientCapabilities._meta` or
`agentCapabilities._meta` in v1 ([protocol.md](protocol.md#the-extension)).

## Methods, client to agent

| v1                               | v2                                                                         | How                                                                                                                                                                                                                                                           | What a v1 party cannot get                                                   |
| -------------------------------- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| `initialize`                     | `initialize`                                                               | `clientInfo` → `info` (`unknown`/`unknown` when absent); capabilities by the migration guide's table; the answer: `info` → `agentInfo`, markers → booleans, `loadSession` true, `list`/`resume`/`close` advertised, `auth.logout` when there are auth methods | Version 0 is `-32022` with `supported: [1, 2]`; a broken version is `-32602` |
| `authenticate`, `logout`         | `auth/login`, `auth/logout`                                                | renamed                                                                                                                                                                                                                                                       | A harness without `auth.logout`: `-32601`                                    |
| `session/new`                    | `session/new`                                                              | stdio servers gain or lose `type`; `args`, `env`, `headers` default to `[]` for v1; options renamed; `modes` made from the `mode` option; commands sent as `available_commands_update` after the answer                                                       | SSE servers (v2 has none); v2's initial `configOptions`                      |
| `session/load`                   | `session/resume` with `replayFrom: start`                                  | for a harness, a resume with replay is `session/load`, then `replay_complete` and an `idle` snapshot before the answer                                                                                                                                        | A harness without `loadSession`: `-32602`                                    |
| `session/resume`                 | `session/resume`                                                           | without `replayFrom` both ways; the snapshot before the answer is the translator's                                                                                                                                                                            | A harness without `sessionCapabilities.resume`: `-32602`                     |
| `session/prompt`                 | `session/prompt`                                                           | v1 client: the `{messageId}` answer is held and the prompt answered at the session's next `idle` with its stop reason. v1 harness: the user message, the `{messageId}` answer and `running` are said at once, and v1's answer becomes the `idle`              | `idempotencyKey`                                                             |
| `session/cancel`                 | `session/cancel`                                                           | passes                                                                                                                                                                                                                                                        |                                                                              |
| `session/close`                  | `session/close`                                                            | passes                                                                                                                                                                                                                                                        | A harness without `close` is sent `session/cancel`, and the core answered    |
| `session/list`, `session/delete` | same                                                                       | pass                                                                                                                                                                                                                                                          | A harness without the marker: `-32601`                                       |
| `session/set_mode`               | `session/set_config_option` of the `mode` option                           | answered `{}`, then `config_option_update`                                                                                                                                                                                                                    | A session with no `mode` option: `-32602`                                    |
| `session/set_config_option`      | same                                                                       | v1's bare `value` ↔ `type: "id"`; `type: "boolean"` kept; to a harness whose mode option came from `modes`, `session/set_mode`                                                                                                                                | Another `type`: `-32602`                                                     |
|                                  | `tool_call/cancel`, `terminal/cancel`, `session/options`, other v2 methods |                                                                                                                                                                                                                                                               | `-32601` to the core                                                         |

## Methods, agent to client

| v1                                           | v2   | How                                                                                                                                                                  | What a v1 party cannot get                                                                                                     |
| -------------------------------------------- | ---- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `session/request_permission`                 | same | v1 `toolCall` ↔ v2 `title`, `subject`: the title from the tool call's (else "Permission requested"); a `command` subject becomes a tool call titled with the command | `description`; options of a kind v1 lacks (none left: the core is answered `cancelled`); an outcome v1 lacks reads `cancelled` |
| `elicitation/create`, `elicitation/complete` | same | pass; `pattern` is dropped toward v2                                                                                                                                 | A client without `elicitation` is not asked: the core gets `-32601`; values v1 cannot hold are dropped from a v2 answer        |
| `fs/*`, `terminal/*`                         |      |                                                                                                                                                                      | A harness that asks is answered `-32601`: the daemon offers no file system or terminal                                         |
| `$/cancel_request`                           | same | passes; a question the client never saw is not withdrawn                                                                                                             |                                                                                                                                |

## `session/update` kinds

| v1                                              | v2                                                              | How                                                                                                                                     | What a v1 party cannot get                                                                                |
| ----------------------------------------------- | --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `*_chunk`                                       | `*_chunk`                                                       | a v1 chunk without `messageId` gets one: the same id while chunks of one kind follow each other, a new one after another update or turn | Content blocks of a type v1 lacks                                                                         |
|                                                 | `user_message`, `agent_message`, `agent_thought`                | one v1 chunk per block                                                                                                                  | A replacement or a clear: v1 chunks only append                                                           |
| `tool_call`, `tool_call_update`                 | `tool_call_update`                                              | the first for an id is v1's `tool_call` (titled with the id when it has no title); `null`s dropped toward v2                            | `null` clears; `paused` reads `pending`, `cancelled` `failed`; unknown kinds read `other`; `capabilities` |
|                                                 | `tool_call_content_chunk`                                       | a `tool_call_update` with the content so far (256 items at most)                                                                        |                                                                                                           |
| diff content                                    | diff content                                                    | v1 → v2: one change, `add` or `modify`, no patch. v2 → v1: a text block with the patch, else the changes listed                         | Old and new text toward v2; a structured diff toward v1                                                   |
| terminal content                                | terminal content                                                | v1 → v2: dropped, v1's is the client's to run. v2 → v1: kept, and its updates sent as `_ai.localix/session/terminal`, with `ai.localix/terminals` | Without `ai.localix/terminals`: the item, `terminal_update`, `terminal_output_chunk`                      |
| `plan`                                          | `plan_update` (`items`)                                         | one plan id per session                                                                                                                 |                                                                                                           |
| `plan_update`, `plan_removed`                   | same                                                            | to a client without `plan`: the legacy `plan`, emptied on removal                                                                       | Markdown plans without `plan`; entries with a priority or status v1 lacks                                 |
| `current_mode_update`                           | `config_option_update`                                          | of the `mode` option; v1 also gets `current_mode_update` when its value changed                                                         |                                                                                                           |
| `config_option_update`                          | same                                                            | `id`/`group` ↔ `configId`/`groupId`                                                                                                     | Boolean options without `session.configOptions.boolean`; option types v1 lacks                            |
| `available_commands_update`                     | same                                                            | `type: "command"` and input `type: "text"` added or removed                                                                             | Commands and inputs of other types                                                                        |
| `subagent_update`, `session_message*`           | same                                                            | pass                                                                                                                                    | Without `subagents`; nor anything of a subagent's own session                                            |
| `notice`                                        | same                                                            | passes                                                                                                                                  | Without `session.notices`                                                                                 |
| `compaction_update`, `compaction_summary_chunk` | same                                                            | pass                                                                                                                                    | Without `session.compaction`; an update without `status`                                                  |
| `session_info_update`, `usage_update`           | same                                                            | pass                                                                                                                                    |                                                                                                           |
|                                                 | `state_update`                                                  | read for the prompt lifecycle; with `ai.localix/state`, also sent as `_ai.localix/session/state`                                        | Without `ai.localix/state`: not said                                                                      |
|                                                 | `replay_complete`, `cursor_update`, `prompt_suggestions_update` |                                                                                                                                         | Not said                                                                                                  |

## Capabilities

| v1                                                                  | v2                                     | How                                                             |
| ------------------------------------------------------------------- | -------------------------------------- | --------------------------------------------------------------- |
| `clientCapabilities.auth.terminal`                                  | `capabilities.auth.terminal`           | `true` ↔ `{}`; the daemon's `initialize` to a harness says both  |
| `clientCapabilities.elicitation`                                    | `capabilities.elicitation`             | kept                                                            |
| `fs`, `terminal`, `plan`, `subagents`, `session.*` of a client      | none                                   | kept by the translator; they decide what the client is sent     |
| `clientCapabilities._meta["ai.localix/terminals"]`                  | none                                   | ours: kept by the translator, display terminals for a v1 client |
| `clientCapabilities._meta["ai.localix/state"]`                      | none                                   | ours: kept by the translator, state snapshots for a v1 client   |
| `promptCapabilities.*`, `mcpCapabilities.http`                      | `session.prompt.*`, `session.mcp.http` | booleans ↔ markers; MCP stdio is implicit in v1, explicit in v2 |
| `loadSession`, `sessionCapabilities.list`/`resume`/`close`          | the v2 baseline                        | a v1 harness's markers decide what it is asked                  |
| `sessionCapabilities.delete`/`additionalDirectories`/`systemPrompt` | `session.*`                            | kept                                                            |
| `auth.logout`                                                       | a non-empty `authMethods`              |                                                                 |
| auth method `id`, terminal `env` object                             | `methodId`, `env` entries              | renamed; the `agent` type is v1's default form                  |

## Errors

Error answers pass unchanged: JSON-RPC codes are the same in both versions. A v1 client's turn
that fails after its prompt was taken gets the `error` of the `idle` update as its error answer. A
v1 harness's error answer to a prompt becomes an `idle` update with `stopReason: "error"` and that
error. An `idle` with no stop reason, or one v1 lacks, answers a v1 prompt `end_turn`: the turn
ended and nobody reported a failure.

## What a v1 party loses

- State updates, for a client without `ai.localix/state`; replay and cursor updates, and the
  `usage` of an `idle`.
- The `replay_complete` marker; a v1 client knows a load ended by its answer.
- Idempotent prompts: a v1 harness is never sent the key.
- Diff patches toward v2, and structured diffs toward v1.
- Display terminals, for a client without `ai.localix/terminals`, and a v1 harness's
  client-run terminals.
- Boolean options for a client without `session.configOptions.boolean`.
- Whole-message replacements and clears, which v1 chunks can only append to.
- `tool_call/cancel`, `terminal/cancel` and the `paused` status.
- A v1 harness sees no client capabilities in the daemon's v2 `initialize` but v1's
  `clientCapabilities.auth.terminal` (said beside v2's, so it lists its terminal sign-ins), so it
  sends no elicitation, plan operations or subagent updates it would gate on them.
- Stable message ids across a replay, from a v1 harness that sends chunks without a
  `messageId`: the ids the translator gives them live and on a `session/load` differ, so a v2
  client cannot match a replayed message to the one it saw (v2 asks a retained user message to
  keep its prompt's id; a v1 harness never learns it).
