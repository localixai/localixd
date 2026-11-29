# Fixtures of `localixd-e2e`

Data, committed, that hold this crate's wire byte for byte (V4). The interop vectors are the
contract of the encrypted channel: this crate passes them, and the browser's side must pass the
same vectors, so the two ends meet on the same bytes.

| File                  | Holds                                                                                                                                                                                                                                                                                                              |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `interop.json`        | the `IK` and `XXpsk3` handshakes from fixed keys and ephemerals (every message), the frames each side sealed after them, ten frames rekeyed every 3, the verdict on 17 plaintexts a peer could send (flags, deflate, junk, cut streams, bombs), typed pairing codes and their keys, public keys and fingerprints, a pinned low-order key |
| `rust-frames.json`    | the frames this crate seals after the recorded `IK` handshake, which the browser's side must open                                                                                                                                                                                                                  |
| `noise-vectors.json`  | cacophony's Noise vectors for the two protocols spoken (`Noise_IK_25519_AESGCM_SHA256`, `Noise_XXpsk3_25519_AESGCM_SHA256`), unchanged; the file's `source` names the revision                                                                                                                                      |

`tests/interop.rs` replays `interop.json` (the same handshake bytes, every recorded frame opened,
every uncompressed frame sealed to the same bytes, the same verdicts, codes, keys and fingerprints)
and fails when this crate seals other frames than `rust-frames.json` holds. Compressed frames may
differ between the two ends by design: the browser deflates with zlib, this crate with
`miniz_oxide`, and any valid deflate-raw stream opens on either side. `tests/vectors.rs` runs
`noise-vectors.json` through snow.

These files are the contract the code is held to, never regenerated from another program. A change
to the wire is a change to them, made by hand and reviewed with the change that needs it; the
browser's side is then held to the new vectors too. The one file this crate writes is
`rust-frames.json`, and only for a reviewed change to sealing:

```sh
LOCALIXD_E2E_RECORD=1 cargo test -p localixd-e2e --test interop
```

The keys here are fixed test keys, never a real device's.
