# ADR 0009: shell-app lifecycle decision layer and the zbus flip

- status: accepted (T4.1, 2026-11-21)
- supersedes: none (extends ADR 0003 layer-shell panel and ADR 0007 #3 budget deferral)
- evidence: `docs/evidence/0010-t41-zbus-budget.txt`, `docs/evidence/0010-t41-panel-regress/`

## Context

M2 turns the T2.2 static top bar into the desktop shell-app: tasklist
(T4.2), SNI Watcher/Host (T4.3), minimal DBusMenu tray (T4.4) and the
`org.freedesktop.Notifications` service (T4.5) all live in one process
behind one entry. Plan §5.3 fixes the lifecycle contract — panel mode
resident, notify-only grace-exits when idle, exit revocable during the
window, crash-reactivatable — and §11 demands a *bounded* state machine
with exit-on-disconnect. Separately, ADR 0007 #3 deferred the zbus
budget review to M2 ("M2, which needs full zbus for
SNI/notifications, re-runs that review"); this ADR runs it.

## Decisions

1. **The shell-app keeps the crate/binary name `m0-panel`.** A rename
   (`m0-shell`) would churn every harness script, evidence glob and doc
   reference for zero behavioral gain; the crate description already
   says "panel" and the plan calls the process "the shell". M4 packaging
   may revisit if a user-facing name is needed; not an M2 concern.
2. **Lifecycle is a pure decision layer** (`crates/m0-panel/src/lifecycle.rs`):
   `step(Phase, Event) -> Transition{phase, effects}` — no clocks,
   sockets or threads inside; time enters as `Tick(Duration)` payloads,
   effects leave as values the loop maps to log-stable tokens
   (`grace-elapsed` / `shutdown` / `disconnected` / `ExitRevoked` /
   `GraceStarted`). The event loop wires it in T4.5; until then it ships
   unit-tested and dead-code-allowed.
3. **Grace parameters** (named constants, single source): `GRACE_PERIOD
   = 10 s`, `TICK_MAX = 250 ms` (an oversized caller tick is clamped so
   accumulated idle cannot jump past reality — bounded machine).
   `WorkDrained` starts the window *once*; re-assertions never extend
   it. `WorkArrived` during grace revokes the exit and a later drain
   starts a fresh full window.
4. **Mode and reactivation**: `mode_for_start(has_compositor)` → Panel
   when a compositor is reachable, else NotifyOnly (bus activation
   without a seat degrades to notify-only instead of refusing service).
   Crash reactivation goes through the same single entry with
   `reactivate_delay(attempt)`: 0.5 s doubling, 8 s cap, give up after
   5 attempts (§11 "外部有界退避" — bounded, then stop). Disconnect and
   shutdown outrank every other event in every phase.
5. **The zbus flip is approved as measured.** m0-panel takes
   `zbus = { workspace = true }` (features `async-io + blocking-api`,
   which equals the crate's own `default`; no tokio). m0-launcher's
   optional/off arrangement is untouched, so the M1 release closure and
   its §9.2 numbers stand. Budget re-review (full raw data in
   `docs/evidence/0010-t41-zbus-budget.txt`):

   | metric | before | after | delta |
   |---|---|---|---|
   | workspace `Cargo.lock` packages | (M1 state) | same | **0 new packages** (1-line lock diff, the m0-panel dep edge) |
   | zbus closure vs `m0-launcher --features dbus` tree | — | subset | 0 crates outside the already-vendored closure |
   | m0-panel normal dep tree (unique) | 38 | 111 | +73 (all pre-existing workspace/vendored crates) |
   | m0-launcher release binary (zbus linked **and used**; the M1 shipped binary is the honest probe) | 16,277,016 B | 16,753,432 B | **+476,416 B (+2.9 %)** |
   | m0-panel release binary today | 708,184 B | 708,184 B | 0 — the linker prunes the not-yet-referenced zbus; the true linked cost lands with T4.3–T4.5 wiring and is re-measured at T4.6 against the same probe |
   | warm start, 30× `--help` median | 2.85 ms (no-dbus) | 2.77 ms (dbus) | within noise (±0.1 ms run-to-run) |
   | one-time warm rebuild cost | — | 77.5 s | cached afterwards |

   Verdict: well inside the "no new dependency packages" red line from
   the M2 plan and the §11 supply-chain row (`--locked`, unified
   feature/runtime); flip executed in `crates/m0-panel/Cargo.toml`.

## Consequences

- T4.5 wires `step()` into the loop; the tokens above become the
  harness's grep anchors (same philosophy as `DBUS_NAME_DEGRADED`).
- T4.6 re-runs the binary-size row once SNI/DBusMenu/Notifications
  actually reference zbus; if the linked delta exceeds the launcher
  probe by more than the new features explain, that is a review trigger,
  not a silent pass.
- `REACTIVATE_*`/`GRACE_*` constants are the only tuning surface;
  changing them requires editing this ADR's status note (§9.2-style
  budget discipline).

## Status note (T4.6 binary-size re-measure, 2026-11-21)

The promised re-run of the binary-size row happened at `v0.9.4-t45`/T4.6
(raw data `docs/evidence/0015-t46-m2-closeout/m2-numbers/binary-deps.txt`):

- release `m0-panel`: 708,184 B -> **3,363,936 B** (+2,655,752 B) — the
  true linked cost of SNI + DBusMenu + Notifications now that zbus is
  referenced, exactly the "lands with T4.3–T4.5 wiring" case above.
- launcher probes byte-identical (16,277,016 / 16,753,432 B; sha256
  archived) and `Cargo.lock` stays at 538 packages from M1 through T4.5
  (zero new dependency packages across M2).
- No review trigger: the panel delta is explained by the new features
  (zbus closure + popup/input wiring), no new crates entered the tree.

## Status note (D1 route A, 2026-11-25)

Decision 5's feature set (`async-io + blocking-api`, "no tokio") holds
only while `m0-panel` is built without the tokio feature. The M4 idle
budget (plan §9.2) forced the switch: ADR 0013 enables zbus `tokio` for
`m0-panel` and records the measured cost (3 lockfile crates, +12.1 %
panel binary under the per-package locked build — +13.5 % when the whole
workspace is built in one invocation, suite 3 — and the
feature-unification hazard for the two sibling binaries). The
size/no-new-crate verdicts above describe the pre-D1 closure; the
current closure is in `docs/evidence/0025-t70-m4-closeout/`.
