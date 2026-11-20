# ADR 0007: D-Bus name wrapper, terminal adapter and startup-id export (T3.4)

- Status: Accepted
- Date: 2026-11-20
- Follows: ADR 0006 (singleton + activation token)

## Context

ADR 0006 #1 deferred the D-Bus side of the singleton to T3.4: the socket
keyed by (runtime dir, Wayland display) is the forwarding channel, and
"a bus name can later replace or wrap this seam". The T3.3 changelog
also moved three diagnostics to this batch: `Terminal=true` entries
still die on `UnsupportedTerminal` with no remedy line, the launcher
never exports `DESKTOP_STARTUP_ID` alongside the xdg-activation token,
and the deployment story says the session bus becomes a requirement
from T3.4 on (discovery layer only — it is not the IPC path).

## Decision

1. **Bus name wraps the socket; the socket stays the channel.** The
   owner (the process that bound the singleton socket) additionally
   requests the well-known name `org.m0.Launcher` on the session bus.
   The name is a deployment/discovery wrapper only: toggles, forwarded
   tokens and intent still travel over the unix socket, so a bus-less
   session keeps working exactly as before.
2. **Registration failure degrades, never blocks** — same philosophy as
   `SINGLETON_DISABLED`. Any failure (feature off at build time, no
   session bus, connect error, name taken) logs
   `DBUS_NAME_DEGRADED name=org.m0.Launcher reason=<token>` and the
   launcher continues socket-only. Success logs
   `DBUS_NAME_OK name=org.m0.Launcher`; clean exit releases the name
   best-effort.
3. **zbus is optional, default off (the §9.2 dependency review).** The
   launcher's release binary is ~16.3 MB; an unconditional zbus closure
   (zbus + async-io + executor + nix + ...) grows it by roughly 10%+
   with zero M1-required benefit, and §9.2 flags >10% closure growth
   for review. So: cargo feature `dbus` (default off) adds vendored
   zbus `=5.19.0` (offline vendor snapshot already covers its full
   closure); M1 release builds are bit-for-bit unaffected, deployments
   that want bus discovery build `--features dbus`, and M2 — which
   needs full zbus for SNI/notifications — re-runs the budget review
   and flips the default with its own ADR. Rejected alternatives:
   unconditional zbus (budget, above) and a hand-rolled minimal wire
   client for Hello/RequestName (protocol liability that M2 deletes
   again; not worth ~300 lines of throwaway marshalling).
4. **Terminal adapter = configured argv prefix, env-sourced.**
   `Terminal=true` entries wrap through the command configured in
   `M0_TERMINAL` (e.g. `M0_TERMINAL='foot -e'`), tokenized with
   launch-core's Exec tokenizer — the same quoting rules as `Exec`,
   no shell. The plan becomes `adapter_argv ++ entry_argv`. Unset or
   empty means *no adapter*: the plan keeps the diagnosable
   `UnsupportedTerminal` error and the launcher logs
   `TERMINAL_ADAPTER_ABSENT env=M0_TERMINAL entry=<desktop-id>` so the
   remedy is one grep away. There is deliberately no default terminal:
   fabricating one would silently launch the wrong emulator. A config
   file / settings integration is M3 scope (settings crate); the env
   seam is the stable contract.
5. **A granted/forwarded token is exported twice.** When a launch
   carries an activation token, the child gets both
   `XDG_ACTIVATION_TOKEN` (xdg-activation, ADR 0006) and
   `DESKTOP_STARTUP_ID` (startup-notification compatibility readers —
   GLib/GTK apps still honour it) with the same value. The log line
   `STARTUP_ID_EXPORTED len=<n>` records the export; the value itself
   is never logged, same rule as `TOKEN_*`.

## Consequences

- The reference deployment documents a session bus from T3.4 on
  (`docs/bindings/session-notes.md`); the launcher treats its absence
  as a first-class degraded mode, not an error.
- Harness run H proves all three seams: a `Terminal=true` fixture
  launched through a recording fake terminal (argv prefix + entry argv
  + both token env vars in the recorded environment), the bus branch
  (`--features dbus` binary under `dbus-run-session`: `DBUS_NAME_OK` +
  `NameHasOwner org.m0.Launcher = true`), and the degraded branches
  (feature-off binary under a bus logs `reason=feature-disabled`;
  feature-on binary without a bus logs `reason=no-session-bus`; both
  still open and exit cleanly).
- launch-core gains `LaunchRequest::terminal_adapter`; callers that
  pass none see the exact pre-T3.4 behavior (`UnsupportedTerminal`).
- The `dbus` feature binary is built and exercised by the harness but
  not shipped as the M1 release artifact; M2 revisits.
