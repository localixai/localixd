# Fixtures of `localixd-contracts`

The two schemas the contract crate is held to, committed as data.

| File                     | Holds                                                                                                                                                                                                           |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ai.localix.schema.json` | the JSON Schema of the daemon's additions to ACP: every `_ai.localix/*` method both ways, every notification, every `_meta` key `ai.localix/*`, the shapes named on their own and the `data` of the error codes |

`tests/schema.rs` holds every Rust type of the contract to `ai.localix.schema.json` both ways:
what the schema takes parses, what it refuses does not, but where `tests/schema/check.rs`'s
`REFINED` says why Rust refuses more. `tests/acp_drift.rs` compares the schema crate's own
definitions with the SDK's, and fails unless they differ exactly where `tests/acp/drift.json` says.

These files are the contract the code is held to, never regenerated from another program. A change
to the wire is a change to `ai.localix.schema.json`, made by hand and reviewed with the Rust types
that follow it. A new SDK version replaces `../../schema/acp-sdk/` whole (the schema, its licence, `VERSION`)
and updates `tests/acp/drift.json` in the same reviewed change.

The ACP v2 schema itself is in `schema/acp-sdk/` at the crate's root (its own README), the one copy the drift test and the conformance suite both read.
