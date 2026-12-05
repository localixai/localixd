# Fixtures of `localixd-config`

Data, committed: the contract this crate is held to (V4, V5). The tests read it; nothing writes it.

| File            | Holds                                                                                                                                                                                                                                                                           |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `recorded.json` | answers on seeded, generated files: `harnesses.toml` read, merged and resolved on six machines; definitions read; `access.toml` read and edited; `daemon.toml` read and its link set; link and page URLs; icons and their problems; joined paths; `devices.json`; version lines |
| `added.json`    | the two harnesses the record had installed before its own `added` (a short icon; a plain command, since resolution only carries it): the record's input. The record called them presets; their `source` reads `installed` since the daemon has none of its own (2026-11-28) |

`tests/config/recorded.rs` replays `recorded.json` and counts, per section, the cases where this
crate answers otherwise. Four differences are kept on purpose: a `limits.at` outside `_meta`,
which the record accepts and the daemon could never read, this crate refuses
(`localixd_harness::rules::MetaPath`, 2026-11-28); and a URL whose host is outside ASCII, which
a browser runs through IDNA and the record accepts, this crate refuses (`localixd_harness::url`). In `daemon.toml`, `[listen] tcp` takes any IP literal (2026-12-05): a host other machines reach, which the record refuses, this crate reads and `serve` refuses at start unless `allow` and `insecure` are set (protected mode); and a `127.` host that is no IP address (`127.999.0.1`), which the record's pattern accepts and no socket can bind, this crate refuses. The edits are compared by what the edited file says, not its bytes:
this crate edits with `toml_edit` and keeps the person's layout (AGENTS.md R2), so its bytes may
differ from a file written afresh. `tests/config/seeds.rs` also runs the fuzz targets' properties
over every text the record holds.

A change to the data is a change to the contract: it is made by hand, in the same change as the
behaviour it records, and reviewed case by case. It is never regenerated from another program.
Check it with:

```sh
cargo test -p localixd-config --test config recorded::
```
