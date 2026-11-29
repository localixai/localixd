# Fixtures of `localixd-store`

The store's on-disk format, recorded. The format is a contract of its own: a machine's
`daemon.db` must open with every session id its clients hold, so a build never reads a file of its
own version differently from the build that wrote it.

| File                   | Holds                                                                                                                                                                                                                                                  |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `recorded-format.db`   | a `daemon.db` of `STORE_VERSION` 5 (`pragma user_version`), the tables `sessions` (`id`, `harness`, `harness_session`, `cwd`, `title`, `kept`) and `harness_facts` (`harness`, `facts` as a JSON object), in WAL mode with an empty WAL: three sessions (two kept by their harness, one rebound and not kept), one removed, facts for two harnesses, two rows damaged by hand |
| `recorded-format.sql`  | the statements the file was made with by hand, in order (`sqlite3 recorded-format.db < recorded-format.sql`), to review it by                                                                                                                       |
| `recorded-format.json` | what the file reads back as: each session's record, the removed id, and each harness's facts (the damaged rows and a harness never seen as nothing known)                                                                                              |

`tests/store/recorded_format.rs` opens a copy of the file and holds the store to the JSON, then
writes to it. These files are the contract the code is held to, never regenerated from another
program. A change to the format raises `STORE_VERSION` (there are no migrations: a file of another
version is refused) and comes with a new recorded file and its JSON, made by hand and reviewed in
the same change.
