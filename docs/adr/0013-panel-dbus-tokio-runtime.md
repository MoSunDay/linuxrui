# ADR 0013 — One dedicated tokio runtime drives every panel D-Bus connection

- Date: 2026-11-25
- Status: **Accepted** (D1 route A for the plan §9.2 idle-wakeup row).
- Scope: `crates/m0-panel` (zbus feature set, `src/dbus_rt.rs`, every
  thread that calls zbus), the workspace feature graph, release binary
  sizes.
- Supersedes: the "no tokio" clause of ADR 0009 decision 5 for `m0-panel`
  only (ADR 0009's size/no-new-crate verdicts are re-measured below).
- Evidence: `docs/evidence/0025-t70-m4-closeout/` (probe, idle, gates),
  `docs/verification/2026-11-25-t70-m4-closeout.md`.

## Context

Suite 2 (`docs/evidence/0024-t69-suite2/`) charged 4.0 of the 5.997
idle wakeups/s to two `async-io` reactor threads: zbus latches its I/O
backend per connection at build time and, built outside a tokio
runtime, picks `async-io`, whose poll is kept alive by a timer. D1a
(event-driven loop) could not touch that; the ≤2/s budget was held, not
relaxed, and the choice went to D1: (a) tokio executor, (b) re-baseline,
(c) fork the `blocking` pool.

The spike probe (`t70-dbus-idle-probe`, fixed VM) measured the same
held session-bus connection per backend: the production shape of route
A — one thread owning a current_thread runtime, workers on the blocking
API under `Handle::enter()` — costs **0.083 ctxt switches/s over 120 s**
(`probe/vm-probe.log`), against 4.0/s for the async-io reactors.

## Decision

1. `m0-panel` enables `zbus = { features = ["tokio"] }` and depends on
   `tokio` (`rt`, `time`, `net`, `sync`; no `macros`, no multi-thread
   runtime of its own). With the feature, zbus's own `block_on` runs
   every blocking-API call on its **global multi-thread tokio runtime**
   (`utils.rs`), so every connection latches the tokio epoll backend at
   build time and the async-io timer-assisted reactor disappears.
   `src/dbus_rt.rs` additionally starts one `current_thread` runtime on
   a dedicated `m0-dbus-rt` thread per process and parks it in
   `block_on(pending())` forever (a current_thread runtime only drives
   its tasks while a thread is inside `block_on`).
2. **Every thread that touches zbus holds `dbus_rt::enter()`** (the
   SNI, notify and menu worker threads; the helper bins `m2-sni-item`
   and `m2-notify-client` and their monitor threads). The main thread
   is not in that list on purpose: it never calls zbus itself, it only
   starts those workers (`sni::spawn`, `dbusmenu::spawn`,
   `notifyd::spawn`), so it holds no guard. A tokio-latched
   connection's `Executor::spawn` calls `tokio::spawn` unconditionally,
   which panics from a thread without a runtime context ("there is no
   reactor running" — reproduced on the host 2026-11-24 with a bare
   `zbus::blocking::Connection::session()` under the feature, and in
   the harness by the two helper bins). The guard is the contract:
   it makes the context exist and lands whatever is spawned under it on
   the `m0-dbus-rt` runtime (`OnceLock` + `EnterGuard`, no cost when
   already inside `zbus::block_on`).
3. Blocking calls stay blocking on their own thread; no async refactor
   of the panel loop.
4. Clock repaint is gated on the rendered text, not the raw second:
   the 12h label has no seconds, so its deadline is the next minute
   boundary (`apploop::clock_delay_from`); 24h keeps 1 Hz because the
   text really changes every second.

## Consequences

- `Cargo.lock` gains exactly three crates (mio 1.2.4, socket2 0.6.5,
  wasi 0.11.1 — tokio's own closure); 540 -> 543 packages, nothing
  removed. deny bans/licenses/sources stay green.
- **Thread topology** (fixed VM, 4 vCPU): 12 threads = the panel's 4 +
  `m0-dbus-rt` + zbus's own global multi-thread runtime (4
  `tokio-rt-worker` epoll/timer workers, parked when idle) + that
  runtime's lazily spawned blocking pool (same default thread name in
  tokio 1.54; 7 `tokio-rt-worker` threads in the SNI-flood scene). The
  blocking-pool threads are transient: both 600 s idle windows start
  with 12 threads, the three pool threads exit ~9 s in (keepalive), and
  the window ends with 9 (`idle*/thread-churn.txt`; the m2-s6 snapshot
  also shows 9). Suite 4 (per-package build): idle PSS 4872 kB (default
  clock) / 5086 kB (12h label) (+363 / +577 kB vs suite 2), resident PSS
  5380 -> 5334 kB across the SNI flood (<=60 MiB budget: 11x margin).
- **Idle cost of the D-Bus side: 5 wakeups / 600 s = 0.008/s** (was
  2,400 = 4.0/s); in the plan §9.1 "no visible change" scene (12h label,
  re-run 2026-11-26) 4 / 600 s. In both windows every one of them sits in
  a single cluster ~9 s into the window: the three lazily spawned
  blocking-pool threads expiring their keepalive and exiting (12 -> 9
  threads, no new thread); afterwards the D-Bus side is silent for the
  remaining ~590 s. The remaining idle wakeups are the clock only: 24h
  label 1,198/600 s (2.0/s, timer + frame reply — periodic UI, reported
  separately under plan §9.2), 12h label 20/600 s (one timer + one frame
  reply per minute boundary) = 24 = 0.040/s total, PASS. See
  `docs/verification/2026-11-25-t70-m4-closeout.md`.
- **Binary size**: panel 3,839,000 -> 4,302,776 B (+12.1 %), above the
  plan §9.2 "growth over 10 % must be reviewed" observation line —
  reviewed here: the growth is the tokio runtime itself (rt/time/net/
  sync, no macros, no multi-thread runtime of its own) with mio/
  socket2/wasi; launcher +0.02 % (16,605,072 B), settings -2.4 %
  (3,048,200 B, built without the unified features for the first time);
  all three +1.7 % (23,564,016 -> 23,956,048 B). The dynamic-library
  closure is unchanged (ldd: libgcc_s/libc only for the panel).
- **Feature unification is a build-graph hazard**: cargo unifies the
  zbus `tokio` feature across every workspace member built in the same
  invocation, so a single `cargo build --workspace` hands tokio (and
  zbus's 4-worker runtime) to `m0-settings` and `m0-launcher` without
  them using it — measured in the first T7 build: settings PSS
  4,394 -> 6,892 kB (+57 %), 4 -> 6 threads, binary +11.9 %; launcher
  binary +2.6 %. The locked VM build therefore builds the three
  packages in separate invocations (`vm-build-vm.sh`); built alone,
  settings/launcher keep the async-io zbus they always had. CI's
  `--workspace` ldd/no-X11 job is unaffected (closure unchanged).
- Per-crate builds (`-p m0-settings`, `-p m0-launcher`) do not unify
  and keep the old feature set; the m0-settings singleton path was
  re-verified under the unified workspace build (T5.4 singleton PASS).
