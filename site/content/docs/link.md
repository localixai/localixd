# The link protocol

A browser or a phone reaches a machine through a service the person names. localixd dials out to
that service and keeps a WebSocket open to it; the service relays each browser's stream to the
daemon as binary frames it cannot read. What follows is enough to write such a service, or the
browser side of one. The daemon knows no service of its own: `localixd link <code> --service <url>`
(or `LOCALIXD_SERVICE`) names it, and any service that speaks what follows will do.

```text
browser ---- wss (the service's own API) ---- service ---- wss, dialled by the daemon ---- localixd
   |                                                                                          |
   +------------- Noise handshake, then sealed ACP frames, end to end -----------------------+
```

The service sees who connects and how many bytes pass. It never holds a key that opens a frame.

## Commands

```sh
localixd link XXXX-XXXX-XXXX --service <url> [--name <shown as>]
localixd link --status       # up or down since when, the service, the last error
localixd unlink              # take the link away
localixd identity            # this machine's key fingerprint, as a paired browser shows it
```

Localix Remote is one service that speaks this protocol. `--service`, else `LOCALIXD_SERVICE`,
names its address (`https://`, or `http://` to this machine). The code is the browser's: the
service shows it when the person adds a machine. `link` derives the code's nameplate and
pre-shared key, sends only the nameplate, and writes what [`POST /daemon/pair`](#post-daemon-pair)
lists into the daemon's folder; its edit of `daemon.toml` keeps the rest of the file and its
comments. A running `serve` takes the change up with no restart. Every browser is a device of its
own, `web-<8 hex of its key's SHA-256>`, with its own grant ([devices.md](devices.md)).

## The parts

| Part                              | Who opens it                         | Carries                                                                                       |
| --------------------------------- | ------------------------------------ | --------------------------------------------------------------------------------------------- |
| `POST <service>/daemon/pair`      | the daemon, once, at `localixd link` | the code's nameplate and the machine's facts; answered with the link's address and credential |
| the link, `GET <link url>`        | the daemon                           | one WebSocket kept open; text frames `{"open": "<id>"}` from the service                      |
| a stream, `GET <link url>/<id>`   | the daemon, when asked               | one browser's stream: binary frames, end to end encrypted                                     |
| the spare, `GET <link url>/spare` | the daemon, ahead of need            | a stream dialled before a browser asks, taken by the next one                                 |

Every dial carries the link's credential as `Authorization: Bearer <token>`. The link's own dial
also carries the machine report (`localix-machine`). TLS, for the link and every HTTPS request,
trusts the system's store only (Security.framework on macOS, the system's bundle on Linux), so a
service behind a private CA the machine trusts works. The link's address is `wss://`, or `ws://`
to a loopback host only (`127.x.x.x`, `localhost`, `[::1]`), for development.

## Pairing codes

A browser of the service makes a pairing code when the person adds a machine, shows it to them,
and tells the service only the code's nameplate. The person types the code into
`localixd link`. Both ends derive the same two values from it:

- The code is 60 random bits written as 12 characters of Crockford's base 32
  (`0123456789ABCDEFGHJKMNPQRSTVWXYZ`, five bits a character, most significant first), shown
  `XXXX-XXXX-XXXX`. A typed code is read in any case with hyphens and spaces dropped; I and L read
  as 1, O as 0.
- K is PBKDF2-HMAC-SHA256 of the 12 characters (no hyphens, upper case) with the salt
  `localix-pair/1` and 200 000 rounds, 32 bytes.
- HKDF-SHA256 with an empty salt and K as its input gives the nameplate (16 bytes, info
  `nameplate`) and the pre-shared key (32 bytes, info `psk`). Neither tells anything of the other.

The service learns the nameplate, which routes the pairing. Only the browser and the daemon know
the pre-shared key. A code lives ten minutes and pairs once. One of the interop vectors, the code
with its nameplate and key as lower-case hex:

```json interop /codes/keys/0
{
  "code": "7K3M-9QPX-T2HV",
  "nameplate": "0121137c3eb14b8d52a51d92c8b59e12",
  "psk": "cc5515534fa912e1cd5be139f7f71fb1ae470c6daac4d3996a78762d1e51a960"
}
```

A browser already paired that manages devices can invite another browser the same way: it makes
a code, sends the daemon its nameplate and key over its own stream
(`_ai.localix/devices/invite`, [protocol.md](protocol.md#ai-localix-devices-invite)), and the new
browser pairs with the code within ten minutes.

## `POST /daemon/pair`

`localixd link <code> --service <service>` derives the nameplate and sends it once, with the
machine's facts, as JSON:

```json link pair-request
{
  "nameplate": "0121137c3eb14b8d52a51d92c8b59e12",
  "name": "ana-laptop",
  "hostname": "ana-laptop.local",
  "version": "0.1.0",
  "home": "/home/ana"
}
```

`name` is what the person calls the machine (`--name`, else its own name), `hostname` its network
name, `version` the daemon's, `home` the home folder of the account it runs as. The service finds
the account that showed the code with that nameplate and answers 200 with where to dial and the
credential to dial with:

```json link pair-answer
{ "url": "wss://service.example.com/daemon/link", "token": "lt_4f9a2c7e1b8d3f6a0c5e9b2d7f1a4c8e" }
```

The daemon takes the answer only when `url` is a link address it dials (above) and `token` is 16
to 4096 printable ASCII characters. It writes `link.token`, `identity.key` (its X25519 key, made on
the first link only), `[link] url` in `daemon.toml`, and an invite for the browser that made the
code under the code's nameplate and key, with the profile `owner`. A running `serve` takes all of
it up with no restart. The service's refusals, as the daemon reads them:

| Status | Body                                        | What the person reads                                      |
| ------ | ------------------------------------------- | ---------------------------------------------------------- |
| 404    | `{"error": "code_unknown"}`                 | the service does not know this code                        |
| 410    | `{"error": "code_expired"}`                 | the code expired or was used                               |
| 429    | `{"error": "...", "retryAfterSeconds": 30}` | too many tries, try again in that many seconds             |
| other  | `{"error": "<word>"}` or anything           | the service refused the code, with the status and the word |

```json link pair-refusal
{ "error": "rate_limited", "retryAfterSeconds": 30 }
```

The call has 15 seconds. The service address is `https://`, or `http://` to this machine only,
with no query or fragment.

## The link socket

`serve` dials `GET <url>` as a WebSocket upgrade with `Authorization: Bearer <token>` and the
header `localix-machine`: the machine's facts as compact JSON (`name`, `hostname`, `version`,
`home`, in that order), base64url without padding, at most 8192 characters. The service reads it
to show the machine as it is now.

```json link machine-report
{ "name": "ana-laptop", "hostname": "ana-laptop.local", "version": "0.1.0", "home": "/home/ana" }
```

is sent as

```text
localix-machine: eyJuYW1lIjoiYW5hLWxhcHRvcCIsImhvc3RuYW1lIjoiYW5hLWxhcHRvcC5sb2NhbCIsInZlcnNpb24iOiIwLjEuMCIsImhvbWUiOiIvaG9tZS9hbmEifQ
```

The name, host name and version are trimmed and 1 to 255, 255 and 64 characters (UTF-16 units);
the home is kept as it is, 1 to 4096. The service answers 101, or a refusal: 401 for a credential
it does not know, 400 for a report it will not take. The daemon says a 400 to the person once as
"update localixd"; any refusal or drop is dialled again.

Once up, the link carries text frames from the service, each `{"open": "<id>"}` (at most 64 KiB;
the daemon reads nothing else and sends nothing on the link itself):

```json link open
{ "open": "s7Hq2LmX9pRt4vWz" }
```

The id is 8 to 128 characters of `A-Z a-z 0-9 _ -`, since it becomes a path segment, and never
`spare`. Anything else on the link is ignored.

### Liveness

The daemon sends nothing on its own. The service pings; the daemon answers every ping with a pong
and counts any frame, ping or pong as heard. After 60 s with nothing heard it calls the link down,
so a machine that slept or a connection that died without a FIN is found within a minute; a FIN
with no close frame is found at once. A service pings a socket quiet for some 25 s (the test relay
pings after 24 s of quiet), well inside the 60.

After a drop the daemon dials again with a backoff that doubles from 1 s to 30 s, each wait taken
at random from its second half, so daemons cut off together come back spread out. A dial not
answered in 10 s is given up and counted as a drop. `localixd link --status` says whether the link
is up, since when, and the last error (`link.status.json`, which never holds the credential).

## Streams and the spare

When a browser wants the machine, the service has two ways to give it a stream:

1. The spare. While the link is up the daemon keeps one stream dialled ahead, `GET <url>/spare`,
   with the same bearer token. The service holds one per machine and binds the next browser to it
   (the test relay closes an older spare `1000` when a newer one comes). The daemon takes the spare
   as a browser's stream when its first frame arrives, then dials a new spare.
2. On request. The service sends `{"open": "<id>"}` on the link; the daemon dials
   `GET <url>/<id>` with the bearer token, and the service joins that socket with the browser's.
   A dial the service refuses (403 for an id it does not hold) is logged and not tried again.

A spare that ends unused, fails or is refused is not dialled again before the link's next up, so a
service that does not do spares costs one dial per link. Streams outlive a drop of the link. Each
stream is one browser's for its life; the service passes binary frames both ways unchanged and in
order, and closes a stream that sends text with `1003`, as the daemon does.

| Limit                     | Value                                     |
| ------------------------- | ----------------------------------------- |
| a frame on a stream       | 32 MiB (`1008 message too large` past it) |
| a frame on the link       | 64 KiB                                    |
| held toward a slow peer   | 4 MiB, then the daemon waits to send more |
| the machine report header | 8192 characters                           |

## End to end

Inside a stream the browser and the daemon run a Noise handshake, then exchange sealed frames.
The one plaintext the relay can read is the header of the first frame.

### The first frame

The browser's first frame starts with one byte in the clear that names the handshake:

| First bytes                | Handshake                          | When                                  |
| -------------------------- | ---------------------------------- | ------------------------------------- |
| `0x01`                     | `Noise_IK_25519_AESGCM_SHA256`     | the browser pinned this daemon's key  |
| `0x02` + 16-byte nameplate | `Noise_XXpsk3_25519_AESGCM_SHA256` | pairing under a code's pre-shared key |

The first handshake message follows the header in the same frame. The Noise prologue of both is
the bytes of `localix-e2e/1` and a zero byte, followed by that header, so nothing sent in the clear
can be changed unseen. The prologue of an open, as hex:

```json interop /ik/prologue
"6c6f63616c69782d6532652f310001"
```

and the header of the vectors' pairing, `0x02` and its nameplate:

```json interop /xxpsk3/header
"020121137c3eb14b8d52a51d92c8b59e12"
```

A daemon that does not know the first byte closes the stream `4426 update`.

### Pairing: XXpsk3

The browser is the initiator, with its own static X25519 key and the code's pre-shared key.

1. Browser: `0x02 || nameplate || message 1` (empty payload).
2. Daemon: it takes the invite held under the nameplate (the first pairing that names a nameplate
   takes its invite, whether it succeeds or not) and answers message 2 (empty payload), which
   carries its static key. No invite: `4403 no_invite`.
3. Browser: message 3, whose payload is its name as UTF-8 JSON:

```json link pairing-hello
{ "name": "Ana's phone" }
```

A wrong code fails message 3: `4400 e2e_failed`. Once message 3 opens, the browser is a device
of its own, `web-` and the first 8 hex characters of the SHA-256 of its public key (more when two
keys share them), with the invite's profile. The browser then pins the daemon's static key from
message 2 and sends `initialize` as its first sealed frame.

### Opening: IK

A paired browser opens every later stream with `IK` to the key it pinned.

1. Browser: `0x01 || message 1`, whose payload is its `initialize` request as UTF-8 JSON.
2. Daemon: message 1 opens only under its own key; one that does not (another key was pinned, or
   the relay changed it) closes `4400 key_mismatch`. A browser key that is no device here closes
   `4403 unknown_key`, a revoked one `4403 revoked`. Otherwise it answers message 2 (empty
   payload) and then the `initialize` answer as its first sealed frame.

### Sealed frames

After the handshake both ends split Noise's keys: the browser (the initiator) sends under the
first and reads under the second; the daemon the other way. Each ACP message is one binary frame:

```text
frame     = AES-256-GCM(key, nonce, plaintext, associated data = empty) || 16-byte tag
plaintext = flags (1 byte) || body
nonce     = 4 zero bytes || the direction's message counter, 64-bit big-endian, from 0
```

- Bit 0 of `flags` says the body is deflate-raw (RFC 1951); every other bit is zero, and a frame
  with another bit set is refused. A body of 1 KiB or more is deflated with a fresh context and
  sent deflated only when that is smaller. Any valid deflate-raw stream opens, whoever's
  compressor made it.
- Each direction calls Noise's `Rekey()` after every 2^20 messages: the next key is the first 32
  bytes of 32 zero bytes sealed under the nonce 2^64 - 1, and the counter goes on.
- A body is at most 32 MiB less 17 bytes, before compression, so a whole frame fits the 32 MiB a
  stream carries. A deflated body that would inflate past that is refused.

A frame changed, dropped, repeated, reordered, cut or reflected fails to open, and the first
failure ends its direction; the daemon closes the stream `4400 e2e_failed`. There is no
resynchronisation: the browser opens a new stream.

### Close codes

The daemon closes a stream it will not serve with a code and a reason in the clear, so the
browser can tell its states apart (a hint only: the relay could forge a close).

| Code   | Reason               | Meaning                                                                        |
| ------ | -------------------- | ------------------------------------------------------------------------------ |
| `4400` | `e2e_failed`         | a frame did not open or was out of place, or a pairing's code was wrong        |
| `4400` | `key_mismatch`       | an open's message 1 did not open: the browser pinned another key               |
| `4403` | `unknown_key`        | the browser's key is no device here                                            |
| `4403` | `no_invite`          | no invite holds the pairing's nameplate                                        |
| `4403` | `revoked`            | the device was revoked, now or before                                          |
| `4426` | `update`             | the first byte names no handshake this daemon knows                            |
| `1000` |                      | the daemon closed the stream (the link was taken away, the daemon is stopping) |
| `1003` | `binary frames only` | a text frame on a stream                                                       |
| `1008` | `message too large`  | a frame over 32 MiB                                                            |

When `identity.key` is lost, `localixd link <code>` links the machine again with a new key, and
browsers that pinned the old one get `key_mismatch` until a code pairs them again.

## Keys and fingerprints

Keys are X25519, 32 raw bytes; the daemon keeps its private key in `identity.key` as PKCS #8
(0600). A fingerprint, what a person compares between `localixd identity` and a paired browser,
is the first 80 bits of the SHA-256 of the public key, as 16 Crockford characters in four groups.
One of the vectors, from the all-zero private key:

```json interop /identities/0
{
  "secret": "0000000000000000000000000000000000000000000000000000000000000000",
  "public": "2fe57da347cd62431528daac5fbb290730fff684afc4cfc2ed90995f58cb3b74",
  "fingerprint": "4CYE-TXT4-4F3T-FY8J"
}
```

## The interop vectors are the contract

`crates/e2e/tests/fixtures/interop.json` holds the channel byte for byte, and a browser's
implementation is right when it passes the same vectors. `cargo test -p localixd-e2e --test
interop` holds the daemon to them. What the file holds:

| Key          | What                                                                                                                                                                                       |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `keys`       | the fixed static and ephemeral keys of both sides (`browser`, `daemon`, `browserE`, `daemonE`)                                                                                             |
| `ik`         | the open: its prologue, each message's payload and ciphertext, the handshake hash, then frames each side sealed (`from`, `n` bytes, `compressible`, `seed`, `sha256` of the body, `frame`) |
| `xxpsk3`     | the pairing: its code, clear header, the three messages, the handshake hash and frames                                                                                                     |
| `rekey`      | ten frames sealed under `key` with a rekey every `every` messages                                                                                                                          |
| `decode`     | 17 plaintexts a peer could send and the verdict on each: the body, or why it is refused (`malformed`, `inflate`, `too_large`)                                                              |
| `codes`      | typed codes and how they read (`parsed`), and codes with their nameplate and key (`keys`)                                                                                                  |
| `identities` | private keys, their public keys and fingerprints                                                                                                                                           |
| `low_order`  | pinning the all-zero public key must fail as a bad key (`key`)                                                                                                                             |

The rekey vectors seal with a rekey every three messages:

```json interop /rekey/every
3
```

A frame's body is `n` bytes made from `seed`, the same on both sides, so a test can seal it and
compare the frame. A `compressible` body is the line
`{"jsonrpc":"2.0","method":"session/update","params":{"n":<seed>}} ` (with its trailing space)
repeated and cut at `n` bytes; any other is the low byte of each step of xorshift32 (`x ^= x << 13;
x ^= x >> 17; x ^= x << 5`, 32-bit) started from `seed | 1`. Deflated frames may differ between two
compressors and still open on both; `crates/e2e/tests/fixtures/rust-frames.json` holds the frames
the daemon seals after the recorded `IK` handshake, which a browser must open.

## What the relay sees

The service sees, and may log:

- the link credential, the machine report and the times the daemon dials;
- each stream's id, when it opens and closes, and the close code and reason;
- the first frame's header byte, and for a pairing its nameplate;
- the size and timing of every frame.

It cannot read a message, learn a browser's static key (it travels encrypted in the handshake),
or change, drop, repeat, reorder or inject a frame without the stream failing. A stolen link
credential lets someone dial as the machine, but no browser opens a stream to it: an `IK` message
1 opens only under the daemon's private key. The relay can always refuse to carry a stream.

## The minimum a service serves

As the test relay in `crates/conformance/src/relay/` serves it:

1. `POST /daemon/pair`: look the nameplate up, answer `{"url", "token"}` (or a refusal).
2. `GET /daemon/link`: check the bearer token and the `localix-machine` header, upgrade, ping
   when quiet, send `{"open": "<id>"}` when a browser wants a stream.
3. `GET /daemon/link/spare`: check the token, upgrade, hold the socket until a browser takes it.
4. `GET /daemon/link/<id>`: check the token and that the id is pending, upgrade, join it to the
   browser's socket and pass binary frames both ways.

How the browser reaches the service (its sign-in, its own WebSocket) is the service's own; the
daemon sees only the frames. [quickstart.md](quickstart.md#write-a-relay-service) walks through it.
