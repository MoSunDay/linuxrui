# Verification: T3.3 singleton entry and activation token

- Date: 2026-11-20
- Component: `m0-launcher` (`--toggle` singleton entry/exit, xdg-activation-v1
  token acquire→forward→inject, owner-crash self-heal, configurable
  focus-loss close)
- Harness: `scripts/sway-headless-launcher.sh` (extended to runs F and G)
- Host: Ubuntu 22.04, sway 1.7 (headless + pixman), unprivileged session user
- Design: `docs/adr/0006-launcher-singleton-and-activation-token.md`
- Compositor binding recipes: `docs/bindings/compositor-keybindings.md`

## What was run

```
cargo build --release -p m0-launcher --locked --offline
bash scripts/sway-headless-launcher.sh \
  /data/caches/opencoder-target/release/m0-launcher \
  /tmp/t33-full2                 # evidence copied to docs/evidence/0006-*
```

One sway headless session, seven launcher runs (A–E regressions from T2.3 /
T3.2 plus the two new T3.3 runs) against six fixture desktop entries:

- **F** singleton toggle cycle: F1 resident owner (`--inject-keys sleep14`),
  F2 second `--toggle` invocation forwards `intent=toggle` plus a simulated
  compositor token (`XDG_ACTIVATION_TOKEN=fwd-harness-token`) to the owner
  and exits 0; the owner closes through the IME-safe dismissal path; F3 a
  third `--toggle` rebinds the socket and maps a fresh popup.
- **G** crash self-heal: `pkill -9` the owner, then G2 `--toggle` rebinds
  over the stale socket (`SINGLETON_STALE_RECOVERED=1`); G3 types and
  activates a TokenProbe fixture (`sh -c 'env > $RUN/token-env.txt'`) whose
  environment records exactly what the child received.

## Results

| Check | Result |
| --- | --- |
| F1 owner binds singleton socket | yes — `SINGLETON_OWNER_BOUND path=.../m0-launcher-wayland-1.sock` |
| F2 forward instead of second surface | yes — `SINGLETON_FORWARDED intent=toggle`, exit 0, no second popup (`f_closed` pixel check) |
| Owner receives forwarded toggle + token | yes — `SINGLETON_TOGGLE_RECEIVED`, `TOKEN_FORWARD_RECEIVED len=17` |
| Owner exits via IME-safe dismissal | yes — composing owner commits first, then closes; `RC_F1=0` |
| F3 third toggle reopens | yes — fresh popup mapped (`f_reopened` pixel check), `RC_F3=0` |
| Stale socket after owner kill -9 | yes — G2 rebinds, `SINGLETON_STALE_RECOVERED=1`, popup mapped (`g_stale_reopened`) |
| G3 tokenless headless launch | yes — `TOKEN_ABSENT reason=no-input-serial`, launch not blocked |
| Child env token evidence (bidirectional) | yes — `TOKEN_CONSISTENT=1`: no token in child env when none granted, token forwarded to child when present (run F path) |
| Never logs token values | yes — logs print length only (`len=17`) |
| Runs A–D regressions (nav/activate/dismiss/filter/frequency flip) | all green, unchanged |
| Run E IME guard (first Escape commits, popup stays) | yes — `e_first_esc_open=True`, `e_after_exit_closed=True`, `RC_E=0` |
| Pixel audit (13 checks) | `pass` — all True |
| Harness exit code | 0 (`PASS`) |

## Notes and platform limitations

- **sway 1.7 headless has no keyboard capability**, so no wl_keyboard
  enter/serial ever arrives: a fresh `--toggle` request cannot obtain a real
  activation token and launches tokenless after the same decision path
  (`TOKEN_ABSENT reason=no-input-serial` — the launch is never blocked,
  matching §5.2 of ADR 0006). The full acquire→`done`→consume lifecycle is
  covered by unit tests (`activation::tests`); the forward→inject half is
  exercised for real by run F (harness-supplied token reaches the owner and
  then the child environment).
- **Focus-grant effect** of an activation token (focus stealing vs
  `LAUNCHED` observation) remains an on-hardware observation item; the
  headless harness cannot observe focus assignment.
- **`--close-on-focus-loss`** defaults to off; the pure decision table
  (`ime::focus_loss`: no-transition→None, composing→Commit, clean
  loss→Close only when opted in) is unit-tested, and headless seats never
  focus so runs A–G are unaffected.
- **Run E timing hardened**: the first full run failed only the
  `e_first_esc_open` pixel check. Artifact timestamps proved a harness
  flake, not a regression — the second scripted Escape landed at E0+4.08
  while the "after first Escape" screenshot landed at E0+4.30, because the
  first frame came up so fast (~50 ms) that the 1.0 s gap between the two
  Escapes no longer enclosed the 4.2 s shot. The gap is now 1.5 s, keeping
  the shot inside the "committed but still open" interval with ≥0.25 s
  margin on both sides; the re-run passes.
- Requests that arrive while the owner is quitting are dropped and logged
  (`SINGLETON_CLOSING_DEDUP`), and the owner unlinks its socket on teardown,
  so normal exits never leave a stale socket behind (G only exercises the
  kill -9 case).
