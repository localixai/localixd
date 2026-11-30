# localixd-core

The sans-IO core of `localixd` (AGENTS.md P1, P2): one state machine that is told what
happened and when, and says what to do. No I/O, no clock, no runtime: the shell
(`crates/localixd/src/shell.rs`) owns it, feeds it inputs from one bounded mailbox, sleeps until
`Core::next_due` and nothing else (E5), and hands each effect to the adapters
(`crates/localixd/src/adapters.rs`).

## The interface

```rust
let effects = core.on(now, input); // drains in order; Effect::Exit once the daemon may end
let due = core.next_due();         // the one moment the shell arms, re-read after every step
```

- `Input` (`src/input.rs`) is every event: `Client(ConnId, ClientEvent)` (opened with its grant,
  a request, a notification, an answer to our ask, closed), `Harness(HarnessConn, HarnessEvent)`
  (the same, and `Ended` when its process exits), `Store(AskId, StoreAnswer)`,
  `Read(AskId, ReadAnswer)`, `Git(AskId, GitAnswer)`, `Watch(WatchEvent)`, `Grants` (every
  device's grant after `access.toml` changed: each open connection is regranted, one whose device
  is no longer let in is closed), `Due`, `Shutdown`. Frames are parsed at the edge
  (`Input::from_client`, `Input::from_harness`): a machine is handed a typed call, or the core
  answers `-32601` or `-32602` itself.
- `Effect` (`src/effect.rs`) is every command: `Client(ConnId, ToClient)` (answer, notify, ask,
  withdraw), `CloseClient`, `Spawn`, `Harness(HarnessConn, ToHarness)`, `Stop`,
  `Store(AskId, StoreCall)`, `Read`, `Git`, `Watch`, `Log`, `Exit`. There is no timer effect:
  due moments are `World::arm` and `next_due`.
- Requests in flight are numbered by the core (`AskId`) and kept with what waits for them and
  where they went, so the end of a peer fails each one (`World::asks_to`).
- `Effect::Exit` comes once the daemon is shutting down, no harness runs and the store has
  answered every call (`World::ended`), so what a client was told is on disk first
  (`tests/sessions/exit.rs`).
- `Boot` (`src/lib.rs`) is what the shell read at start: the harnesses, the run's seed and wall
  clock, access's `Settings` (the daemon's own folder, the ask timeout; `AccessFile::settings`),
  each harness's facts saved by earlier runs (`Store::facts`), so the picker offers a
  harness's options before it answers this run, and each harness's `limits` as the core's own
  `usage::Limits` (made from its definition by `crates/localixd/src/limits.rs`).
- The ACP version (D3) is the shell's, before the core: a connection's frames pass its wire
  (`crates/localixd/src/versions.rs`) before `Input::from_client`/`from_harness` and after each
  `Effect::Client`/`Harness`, so a v1 client or harness reaches the core as v2 and a harness that
  answers another version reaches it as `LOWER_VERSION`.
- The `_meta` boundary (D4) is cut in one place each way: every frame to a harness goes through
  `World::send_harness`, every frame from one through `Input::from_harness`, both with
  `access::boundary` (`tests/boundary.rs`). No family cuts `_meta` itself. Before the cut,
  `boundary::said` reads the `_meta` of a `session/update`'s update or of an answer's result as
  it came, carried beside the cut frame (`HarnessEvent::Notified`/`Answered`'s `said`) for usage
  alone, which takes a window's numbers out of it and passes none of it on.

## Families

Each concern is a **machine** (`src/machine.rs`, `trait Machine`) with its own state, routed by
`src/core.rs`. A machine names its own types for the slots the core routes, and acts only through
the `World` it is lent for one step (`src/world.rs`): answer, notify, ask a client, ask a harness
(`ask_harness`, which starts it on first use), call the store, arm and disarm a due moment, emit
an event, log. A machine never builds a frame, numbers a request, or reads another machine.

| Slot (associated type) | What it is                                                  | Registry it joins    |
| ---------------------- | ----------------------------------------------------------- | -------------------- |
| `Call`                 | a client's request the family serves (`impl route::Family`) | `route::Call`        |
| `Note`                 | a client's notification it takes                            | `route::Note`        |
| `HarnessCall`          | a harness's request it serves                               | `route::HarnessCall` |
| `HarnessNote`          | a harness's notification (`session/update`)                 | `route::HarnessNote` |
| `Waiting`              | what one of its asks waits for, handed back in `answered`   | `machine::Waiting`   |
| `Due`                  | one of its due moments, handed back in `due`                | `machine::Due`       |
| `Event`                | what it tells the other machines, after the step            | `machine::Event`     |

A slot the family does not fill yet is `machine::Unfilled`, a type no value of which is ever
made: it parses nothing and its arms are unreachable without a `match` on nothing. Filling a slot
is replacing the alias with an enum in the family's own file and its `Family::parse`; the
registries already carry the variant. Every event reaches every machine's `event` after the step
that raised it; `closed` is called on every machine when a client leaves.

A client's request goes `initialize` first (else `-32600`), then the access gate
(`Access::gate`: pass, refuse, or hold until `access::Event::Released`), then its family. The
gate reads what a call touches from the family: each family's `Call` implements
`access::touches::Touches` beside its own definition (`sessions/call.rs`, `index.rs`,
`protocol.rs`), matched without a wildcard, so a new variant does not compile until it says what
it touches. A call that names a folder is held while the gate reads the folder's real path
(`ReadCall::Folder`), and decided by it: a link inside a granted folder is decided by where it
points, and so is one into the daemon's own folder. `tests/route.rs` holds every family to the
route's rules: no method claimed twice, every claimed method has its row in the access tables.

## Where a helper's work goes

Each helper owns its files and nothing else. Shared files are not edited, with two exceptions:
a `StoreCall` and `StoreAnswer` variant may be **appended** (with its arm in
`crates/localixd/src/store.rs` and in `crates/testkit/src/fake.rs`), and `Due` may drop `Copy` if
a family's due key carries data.

### b: sessions

Owns `src/sessions.rs`, which becomes `src/sessions/` (`mod.rs` the machine; one file each for
routing to a harness, streams, the book, tail, places, chunk merge, prompt keys, held sessions).
Fills `Call` (prompt, cancel, load, resume, close, options), `Note`, `HarnessCall` (permission,
form, file), `HarnessNote` (`session/update`), `Waiting`, `Due` (quiet periods, idle stops) and
`Event`. Asks the harness through `World::ask_harness` and `notify_harness`, never `Effect`
directly. The conformance case `session_new_through_harness` is b's and c's to make pass: the
model picker and option list in the answer are b's. A session its harness does not keep yet (no
turn: `Live::kept`, the store's `SessionRecord::kept`, marked by `StoreCall::Keep` at its first
prompt taken or a turn the harness says it runs) that the harness no longer finds is made anew there (`sessions/remade.rs`), and its
picker offers every harness however often it is opened; each client is shown the picker its device
may use (`picker::shown_to`, `note_for`). Tests: `tests/moves/restart.rs`, `remade_props.rs`,
`values.rs`; the conformance case `session_reopened_by_a_new_daemon` runs it over five daemons.

### c: the index

Owns `src/index.rs` (then `src/index/`) and `src/io/watch.rs`. Serves `_ai.localix/sessions/*`
(list, list changes, since, rename, delete) as `Call`; listens to `sessions::Event::Created` and
the rest through `event`; sends `_ai.localix/sessions/changed` to every peer with read access
(`World::peers`, `World::notify`); learns outside changes from `WatchEvent` (fill `WatchCall` and
`WatchEvent` and their arm in the adapters). The cursor's epoch is `World::random`.

What is there: `src/index.rs` the machine (`session/list`, `_ai.localix/sessions/since`);
`index/rows.rs` the rows in list order, `listing.rs` the order, pages of 200 and the opaque cursor,
`changes.rs` the numbered changes (1,000 kept), `reads.rs` and `visit.rs` one read at a time per
harness (`session/list` pages, the store's `Records` for sessions met first; what is asked
meanwhile coalesces into the next read), `failed.rs` a read that fails (a first one ends the wait,
told in `_ai.localix/sessions/pending`'s `failed`) and the harnesses no read starts (the pool's
`Pool::refusal`, one that did not start while launched the same way, and one whose read was
answered `-32601`: it has no list), `outside.rs` the folder followed (`WatchCall::Follow`)
and the quiet moment (`OUTSIDE_QUIET_MS`, `Due::Quiet`), `own.rs` the sessions' own events
(`Created` answered by `Event::Listed`, `Turned`, `Titled`, `Deleted`), `tell.rs` who hears.
The shell's half is `crates/localixd/src/watch.rs`: `localixd-fs` watches folded by
`localixd-files`'s `Watches::watch_names`. Tests: `index/tests.rs` (pages, cursors, `Listed`),
`crates/testkit/tests/index/` (case by case, the patched list against its model, `failed.rs` each
way a read fails, and `ends.rs`: every wait on `pending` told its end under random failures).

### d: access

Owns `src/access.rs` (then `src/access/`). Fills the gate's `Ask` decision (a desk asked through
`World::ask_client`, the request held with `Gate::Hold` and released by `Event::Released`), the
guard, the `_meta` boundary (what a client may set and what it is shown), the daemon's own folder
(no session in it), limits, and `_ai.localix/access/*`, `_ai.localix/devices/*` as `Call`.
Changes a connection's grant with `World::regrant`.

`_ai.localix/devices/invite | list | revoke` (`src/access/devices.rs`, `src/io/devices.rs`) are
asked of the shell as `Effect::Devices` and answered by `Input::Devices`; a revoke's new grants
arrive as `Input::Grants` before its answer, so the revoked device's connections are closed
first. Tests: `tests/devices.rs`.

### Files, git, the machine, the pool

`src/files.rs` (`files/call.rs`, `said.rs`, `watches.rs`) serves `_ai.localix/files/*`, `src/git.rs`
`_ai.localix/git/*`, `src/host.rs` `_ai.localix/machine/info` and `_ai.localix/harnesses/list`.
Each call's root is read first as the machine has it (`ReadCall::Folder`, S2), then made by the
shell: `ReadCall::Files` (a `FilesOp`, the shell's `crates/localixd/src/files.rs`),
`Effect::Git` (a `GitOp`, driven over `localixd-git`'s operations by
`crates/localixd/src/git.rs`), `ReadCall::Machine` (`crates/localixd/src/machine.rs`); a refusal is
said in ACP's codes with the SDK's wording (`files/said.rs`). One write of a file at a time:
the next waits for the answer to the one before. A root's watch is
one `WatchCall::FollowFiles` however many connections follow it; its `WatchEvent::Files` is told
to each follower still allowed `files.read` there.

`_ai.localix/harnesses/refresh` (`src/host.rs`) asks the shell for every harness checked again
(`ReadCall::Harnesses`, `crates/localixd/src/catalog.rs`: the registry fetched, then the sources
and versions as at boot) and takes what it found (`harnesses/refresh.rs`): a
harness gone is `missing`, one found speaking neither ACP v1 nor v2 stays `unsupported` while it
is started the same way, and the version its `initialize` said, where its command printed none,
is kept while it is started the same way. One check runs at a time; the refreshes asked while it runs share the next one. What
changed is told to every client before the callers are answered. The machine is checked too when
the first client starts listening, and while one listens, when a folder of the shell's PATH
(`Input::Started`) or an install folder changes (`host/check.rs`, `host/installs.rs`). The shell's
check first makes the adapters of the agents on PATH ready (`crates/localixd/src/warm.rs`) and
reports each step (`Input::Preparing`); the host keeps that report and tells it to every client
as `_ai.localix/harnesses/preparing`, and within `harnesses/list` (`host/preparing.rs`).

The pool (`src/harnesses.rs`, `harnesses/start.rs`, `end.rs`, `idle.rs`, `states.rs`, `warm.rs`) starts a
harness on first use and refuses one by its state (missing, unsupported) or for ending
`CRASHES` times in `CRASH_WINDOW_MS` (until `CRASH_COOLDOWN_MS` after the last end), each in
the SDK's words. A process is let go at once when it answers `initialize` in another
version (its state becomes `unsupported`, `_ai.localix/harnesses/changed` is told) or fails it,
and when nothing has held it for its idle time (`Boot::harness_idle_ms`, `daemon.toml`'s
`[harnesses] idle_minutes`, else `IDLE_MS`): after every step the core asks the sessions whether
they hold each harness (`Sessions::holds`: a watcher, a turn, work beside one, an open
question) and the pool arms one due moment for a ready process held by nothing and no request in
flight, or disarms it (`World::settle_idle`). What was asked of a process let go or ended fails
after the step (`World::failing`); a new process of a harness waits until the one let go has
ended, so two never run at once. `session/options` for a new session warms its harness
(`harnesses/warm.rs`, `World::warm`): started after the answer when it has no process, its idle
stop armed anew from that moment when it has one.

`src/usage.rs` (`usage/limits.rs`, `board.rs`, `resets.rs`, `view.rs`) serves `_ai.localix/usage/*`
(list, refresh, watch, unwatch) and tells `_ai.localix/usage/changed`: the daemon's usage board.
Nothing is read: a harness says its plan's windows itself, in the `_meta` of its updates and
answers, where its definition's `limits` say (`Boot::limits`, plain data the core owns:
`usage::Limits`, paths inside that `_meta`). `Usage::said` takes the one window a `_meta`
speaks of (`Limits::read`: a window name the rules do not know, a use that is not a number or a
word that is not there reads nothing; a use past the window's whole is all of it; a reset that
is not a whole number of its unit is left unsaid), keeps it, and tells each watcher whose device
may read that harness once when its use or reset moved. `list` and `refresh` answer at once what
the board holds; a harness without `limits` is `unavailable`, `not-supported`. Nothing is asked
on a period (E5): the one due moment per harness is its windows' nearest reset (`Due::Reset`),
armed only while someone watches; past it the figure is `stale` and the watchers are told.

### Not to touch

`src/lib.rs`, `src/core.rs`, `src/route.rs`, `src/machine.rs`, `src/world.rs`, `src/input.rs`,
`src/effect.rs` (but the appends above), `src/harnesses.rs` and `src/harnesses/`,
`src/protocol.rs`. A change one of them needs is asked of the core's owner, so two helpers never
merge into one file.

## Evidence

- V1: `src/clock.rs` (deadlines against a map), `crates/testkit/tests/model.rs` (every request
  answered as a model of the protocol's rules says), `tests/route.rs`; `tests/boundary.rs` (no
  key but the trace keys crosses either way), `tests/facts.rs` (the picker from earlier runs'
  facts), `tests/access.rs` (links out of a grant, into the daemon's folder, grants changed).
- V2: `crates/testkit/tests/sim.rs` runs 300 seeds of clients, harnesses that answer late or
  crash, and a moving clock, each held to `Log::check`, each run twice to the same trace; a
  failing seed names its replay (`LOCALIXD_SIM_SEED=<seed> cargo test -p localixd-testkit --test
  sim`). `crates/localixd/tests/sim.rs` runs the real shell on tokio's paused clock the same way.
  A family adds its own invariants to `Log::check` and its own steps to `Op`.
- V7: `benches/core.rs`, its fixture the test kit's quiet run (`Run::quiet`), so it follows the
  core as it changes; `scripts/check` runs every bench once (`cargo test --benches`). Budgets
  50 µs a client call and 150 µs a `session/new`, argued in the file. Measured on an Apple M5 laptop (2026-11-28, criterion medians): `initialize`
  3.5 µs, a method nobody serves 61 ns, a whole `session/new` 0.94 µs.
  `benches/index.rs`: a `session/list` page of 10,000 sessions filtered by `cwd` 0.29 ms
  (budget 2 ms); a whole read of 10,000 with 1,000 changed and told 16.7 ms (budget 25 ms).
  `benches/machine.rs`: a `files/list` of 5,000 entries through the core 0.96 ms, a
  `git/status` of 1,000 files 0.24 ms (budgets 2 ms each).
- The pool and the files family: `src/harnesses/tests.rs` (one start
  however many ask, missing named, the cooldown, a start that ended counted once, another version
  marked and refused, nothing after the end, the idle stop at its moment and the start after it)
  and `tests/model.rs` (512 cases: never two processes of a harness, every request answered or
  failed once, nothing left once every process ended); `src/files/tests.rs` (writes of a file one
  at a time in order, the watches, the refusals). The V2 simulation adds crashes at half rate,
  idle stops and the files, git and machine calls (`crates/testkit/tests/sim.rs`).
- The usage family: `tests/usage.rs`: `daemon.rs` (the usage as a client sees it, a word in an
  update's or an answer's `_meta`, the harness's key never crossing, each device its own
  harnesses), `board.rs` (a reset, one due moment while someone watches), `limits.rs` (4,096
  seeded rules and `_meta` shapes read as a model says, and any JSON read without a panic) and
  `props.rs` (512 seeded scripts of watches, lists, refreshes, words said and a moving clock by
  four devices: every call answered once, each device shown and told only its harnesses, the
  board as the model holds it, each watcher told once per change); `src/usage/tests.rs`.
  `crates/localixd/tests/usage.rs` runs it through the real daemon: a harness with `limits`
  says a window and a watching client hears it. Fuzzed: `fuzz/fuzz_targets/usage_limits.rs`.
