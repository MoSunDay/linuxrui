# ADR 0006: Launcher singleton entry and xdg-activation token lifecycle (T3.3)

- Status: Accepted
- Date: 2026-11-20
- Follows: ADR 0005 (surface modes, geometry, IME seam)

## Context

M1's exit conditions (plan §8) require the entry/exit contract to close
end to end: a compositor keybinding calls `launcher-app --toggle` (§6.1),
exactly one launcher surface exists per graphical session (§5.3), the
second invocation forwards toggle intent plus any compositor-injected
activation token to the owner and exits, an owner crash must heal, and
launches must carry an `xdg-activation-v1` token acquired on a valid
input serial, injected only into the target child (§5.2). Before T3.3 the
token plumbing existed only halfway: `launch-core` modeled
`TokenKind::env_var` and `spawn.rs` already exported
`plan.activation_env` into the child — but nothing ever *acquired* a
token, and repeated invocations stacked surfaces.

## Decision

1. **Singleton mechanism: a keyed unix socket, not a D-Bus name.** The
   owner binds `$XDG_RUNTIME_DIR/m0-launcher-<WAYLAND_DISPLAY>.sock`
   (`singleton::socket_path`). The key is the pair
   (runtime dir, Wayland display): different sessions never share an
   owner, satisfying §5.3's "custom singleton key with Wayland session
   identity" isolation rule without introducing a session-bus dependency
   in M1 (D-Bus activation is T3.4 scope; a bus name can later replace or
   wrap this seam — the `singleton.rs` codec/resolve surface is the
   seam). D-Bus name ownership was rejected for now because the reference
   deployment only *requires* the bus from T3.4 on, and the socket works
   with no daemon at all.
2. **Liveness is proven by connect probe, not pidfiles.** A bind failure
   (EADDRINUSE) is resolved by connecting: a live owner takes the
   forwarded message; ECONNREFUSED means a crashed owner left a stale
   socket — remove and rebind (self-heal, harness run G). No O_EXCL lock
   file or pid liveness check: the socket itself is the liveness oracle,
   immune to pid reuse.
3. **Second-invocation protocol: one text line, then exit 0.**
   `m0-toggle-1<TAB>toggle|show<TAB><token-or->` — the intent plus the
   invocation's own `XDG_ACTIVATION_TOKEN` env (what a compositor
   keybinding would inject). The forwarder exits without mapping a
   surface ("不叠 surface"). A plain (non-toggle) invocation with an open
   owner forwards `show`, which the owner dedups (it is open by
   definition).
4. **Owner-side processing is serial and dedup'd through the existing
   single-slot action channel.** The listen socket is a calloop `Generic`
   source; readable → accept → decode → `singleton::resolve`, pure:
   toggle maps to the *same* `UiAction::Dismiss* the Escape key uses
   (the IME guard commits a composition before closing — no bypass),
   `show` dedups, and anything arriving while the owner is already
   quitting is dropped (`SINGLETON_CLOSING_DEDUP`) so a toggle storm
   cannot cancel a close or queue a reopen behind it.
5. **Token lifecycle: request-on-launch, one-shot, deadline-bounded.**
   `activation.rs` owns the whole path:
   - On Enter, `decide(manager_bound, busy, serial)` picks: request a
     fresh token bound to the last keyboard serial; else launch
     tokenless with a diagnosable `TOKEN_ABSENT reason=...` (headless
     seats have no serial → `no-input-serial`).
   - The launch parks until the token `done` event (max 400 ms; on
     expiry it launches tokenless rather than hanging).
   - The granted token goes through a one-shot `TokenVault` —
     `take()` consumes fresh-first and *removes*: never cached, never
     reused, never visible to a second child. A forwarded token lives in
     the same vault and is consumed at most once.
   - Injection happens only via `Command::env` on the target child
     (`spawn::spawn_plan`); no global env mutation. Logs record
     `TOKEN_REQUESTED/TOKEN_INJECTED/TOKEN_ABSENT` and token *length*
     only — never the secret.
6. **Configurable focus-loss close is conservative by default.**
   `--close-on-focus-loss` (§6.1) closes on a clean focus loss only; an
   open composition is committed first and survives the transition even
   with the flag on (`ime::focus_loss`, unit-tested).

## Consequences

- Keybinding examples (`docs/bindings/compositor-keybindings.md`) bind on
  release and document auto-repeat: sway 1.7 bindings do not auto-repeat,
  and the app-side serial dedup is the second guard regardless.
- The harness (runs F/G) proves: forward-and-exit, IME-safe owner close,
  reopen, `kill -9` self-heal, and token evidence — the target env file
  must match the logged token path in both directions (injected ⇒ env
  present, absent ⇒ env missing). Whether a token actually *grants focus*
  under a real compositor stays an observation item (headless sway gives
  no input serial; the client-side path is complete and exercised up to
  the serial gate).
- Escaping the singleton is non-fatal: a socket error degrades to a
  singleton-less run (`SINGLETON_DISABLED`/stderr line), never blocking
  the launcher.
- Dead-code note: the token `done` handler records a field; the tick
  applies it (`wayland.rs`'s "handlers side-effect-light" rule), which
  also keeps the apply chain visible to rustc's dead-code pass across
  wayland-client's ObjectData vtable.
