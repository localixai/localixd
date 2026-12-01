# Fixtures of `localixd-contracts`

The two schemas the contract crate is held to, committed as data.

| File                     | Holds                                                                                                                                                                                                           |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ai.localix.schema.json` | the JSON Schema of the daemon's additions to ACP: every `_ai.localix/*` method both ways, every notification, every `_meta` key `ai.localix/*`, the shapes named on their own and the `data` of the error codes |

The file has the form of ACP's own schema (`../../schema/acp-sdk/schema.unstable.json`), so one
reader takes the whole protocol through one convention:

- `x-methods` is `{ "agent": …, "client": … }`, by the side that handles the message: `agent` holds
  what a client calls and the daemon answers, `client` what the daemon calls on a client and the
  notifications it sends. An entry is `{ "request", "result", "description" }` or
  `{ "notification", "description" }`; each reference is a plain string, `"#/$defs/<Name>"`.
- Every shape an entry names has `x-side` (`agent` or `client`) and `x-method` (the method's
  name), and no other shape has them. No shape belongs to two methods: one both would use gets a
  def of its own per method, `{ "$ref": …, "x-side": …, "x-method": … }`.
- `x-meta` maps each `_meta` key to its places: `on` says in prose where, `schema` the shape of the
  value, `in` the types whose own `_meta` carries the key there. A name is a def of this file or
  of ACP v2 (`schema.unstable.json`): it resolves to this file's `$defs` if it is there, else to
  ACP's; a name in both is an error. Each has a `_meta` property. A name may be a union
  (`anyOf`/`oneOf`) and then means every variant of it: used only where the key rides on each
  variant, and accepted only when each variant, followed through its `allOf` references, has a
  `_meta` property. Where only some variants carry the key, the variants are listed one by one.
- `x-errors` maps an error code to its message and the shape of its `data`.

`tests/schema.rs` holds every Rust type of the contract to `ai.localix.schema.json` both ways:
what the schema takes parses, what it refuses does not, but where `tests/schema/check.rs`'s
`REFINED` says why Rust refuses more. `tests/schema_form.rs` holds the form above: `x-methods` and
the shapes' `x-side`/`x-method` name each other both ways, and every `in` is a type of exactly one
of the two documents, with a `_meta` (a union: in each variant). `tests/acp_drift.rs` compares
the schema crate's own definitions with the official ACP SDK's schema, and fails unless they
differ exactly where `tests/acp/drift.json` says.

These files are the contract the code is held to, never regenerated from another program. A change
to the wire is a change to `ai.localix.schema.json`, made by hand and reviewed with the Rust types
that follow it, and it regenerates the TypeScript SDK (`bun run gen` in the repository's `sdk/`,
D3) in the same change. A new version of the official ACP SDK replaces `../../schema/acp-sdk/`
whole (the schema, its licence, `VERSION`) and updates `tests/acp/drift.json` in the same
reviewed change.

The ACP v2 schema itself is in `schema/acp-sdk/` at the crate's root (its own README), the one copy the drift test and the conformance suite both read.
