# T3.4 verification: D-Bus name wrapper, terminal adapter, startup-id export

- Date: 2026-11-20
- Scope: ADR 0007 (all five decisions), batch T3.4 / M1 Batch 4
- Binaries: default release `16,262,040` B and `--features dbus` release
  `16,658,840` B (measured zbus closure growth: **+2.44%**, default-off
  keeps the M1 ship closure unchanged; ADR 0007 #3 records both numbers)
- Harness: `scripts/sway-headless-launcher.sh <default> <outdir> <dbus>`
  — full A–H, `PASS`, exit 0. Evidence: `docs/evidence/0007-launcher-*`.

## What was verified, and how

| Claim | Evidence |
| --- | --- |
| `Terminal=true` wraps through `M0_TERMINAL` (argv prefix, no shell) | run H1: fake terminal's recorded argv is exactly the entry argv (`wrap-child --flag one`), `SPAWN_OK program=…/fake-term`, `REAPED_ALL=true`; unit: launch-core adapter tests (4) + terminal.rs parsing tests (6) |
| Adapter absence is diagnosable, not a guess | run H1b: exit 1 + `SPAWN_PLAN_REJECTED … adapter …: ZWrap` + `TERMINAL_ADAPTER_ABSENT env=M0_TERMINAL entry=zwrap.desktop` |
| Token env matches the logged token path, both directions, with the new var | run H1: `TOKEN_ABSENT reason=no-input-serial` ⇔ recorded env has neither `XDG_ACTIVATION_TOKEN` nor `DESKTOP_STARTUP_ID` and no `STARTUP_ID_EXPORTED` line (headless = tokenless, same observation rule as run G3) |
| `DESKTOP_STARTUP_ID` dual export | unit `spawn::tests::activation_token_is_exported_to_both_env_vars`: a real `/bin/sh` child's recorded env carries `XDG_ACTIVATION_TOKEN=…` and `DESKTOP_STARTUP_ID=…` with the same value |
| Bus name registers on a real session bus | run H2 (`--features dbus` under `dbus-run-session`): log `DBUS_NAME_OK name=org.m0.Launcher` + live bus probe `busctl … NameHasOwner s org.m0.Launcher` → `b true` (`0007-launcher-h2-name.txt`) |
| Feature-off build degrades, never blocks | run H3a (default binary under the same bus): `DBUS_NAME_DEGRADED name=org.m0.Launcher reason=feature-disabled`, popup opens/closes, exit 0 |
| No bus at all degrades too | run H3b (dbus binary, address unset): `reason=no-session-bus`, exit 0 |
| A–G regression untouched | full harness rerun: every prior gate green incl. 14-check pixel audit, singleton F/G, token consistency G3 |

## Observation items (carried, not new)

- Whether a granted token *grants focus* under a real compositor still
  needs a keyboard-capable sway ≥1.8 harness (same item as ADR 0005 #4 /
  run G3; the H1 tokenless branch is the headless instance of that rule).
- The name is registered by the UI run; a `--query` headless run takes no
  singleton and no bus name (by design, ADR 0006/0007).

## Commands

```sh
cargo fmt && cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p m0-launcher --all-targets --features dbus -- -D warnings
cargo test --workspace                      # 16 result lines, all ok (92 launcher tests)
cargo build --release -p m0-launcher
cargo build --release -p m0-launcher --features dbus
scripts/sway-headless-launcher.sh <default> <outdir> <dbus>   # PASS exit 0
```

## Review (six sections, batch gate)

1. **Scope**: all five ADR 0007 decisions implemented; nothing from
   T3.5 pulled in; §9.3 clipboard ownership explicitly deferred to the
   T3.5 table (changelog scope-check line), not silently dropped.
2. **Design**: bus wraps, socket forwards (ADR 0006 seam untouched);
   degrade-not-block mirrors `SINGLETON_DISABLED`; `DoNotQueue` makes a
   taken name an immediate diagnosable degrade; no default terminal
   (fabricating one would launch the wrong emulator).
3. **Implementation**: pure cores (`adapter_from_value`,
   `register_with` decision layer, launch-core wrap) stay testable
   without daemons; logging follows module conventions; token values
   never logged (length only); file limits: dbus_name 185, terminal
   141, harness 584 (< 800 iterating cap).
4. **Tests & evidence**: 11 new unit tests + real-child dual-export
   test; full harness A–H PASS exit 0 on both binaries; first run's
   H3a red was a binary-copy mistake (documented), fixed, then a full
   rerun — no single-point reruns.
5. **Docs**: ADR 0007, session-notes.md, this record, changelog with
   the manual-commit-gate note, 8 evidence files.
6. **Risks & leftovers**: zbus startup cost on feature builds is
   unmeasured against the warm-P50 budget (default-off makes it
   non-blocking for M1; M2's budget review must measure it); D-Bus
   activation by name stays M2; focus-granting of tokens remains a
   keyboard-harness observation item.

Verdict: PASS — no P0/P1 findings; P2s are the recorded leftovers
above.
