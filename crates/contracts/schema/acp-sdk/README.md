# The ACP schemas

Two files of the official Agent Client Protocol schema, as published in `@agentclientprotocol/sdk`
2.9.1 (Apache-2.0: see `LICENSE`; `VERSION`). They are copied, not fetched, so no package manager
is needed, and each is replaced only with a pin of the protocol raised in its own change.

| File                  | In the package               | SHA-256                                                            |
| --------------------- | ---------------------------- | ------------------------------------------------------------------ |
| `schema.unstable.json` | `schema/v2/schema.unstable.json` | `dccabd97e7867822dfb086a5090771d4bdc44e795a9143306623bb0db20b6199` |
| `v1.schema.json`      | `schema/v1/schema.json`      | `79fbeccc5cb5668259ee35ff7440ffd79eaf813742366ac06f707b98bbf789db` |

`schema.unstable.json` is ACP v2, the unstable draft: the daemon's own model. The contracts' drift
test compares the Rust types with it (`tests/acp_drift.rs`), and the conformance suite checks every
message the daemon sends a v2 peer against it (`crates/conformance/src/schema.rs`).

`v1.schema.json` is stable ACP v1, the version a v1 client or harness speaks through the
translator (`crates/acp1`). The conformance suite checks every message the daemon sends a v1 peer
against it, and the translator's tests check every frame it makes for one. It is the stable
schema, not v1's unstable one: the daemon sends a v1 peer nothing that only the unstable v1 draft
defines.
