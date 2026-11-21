# ADR 0008: Application-side D-Bus activation (T3.6)

- Status: Accepted
- Date: 2026-11-21
- Follows: ADR 0007 (D-Bus name wrapper, terminal adapter, startup-id
  export — same `dbus` feature gate and never-log-token rule)

## Context

§6.1 requires `DBusActivatable=true` entries to launch through
`org.freedesktop.Application` rather than `Exec`. The T3.5 closeout
review (§8 condition 2) left this the single M1 gap (P1-a): the
launcher could parse the key (desktop-entry `d_bus_activatable`,
already surfaced since T3.1) but never acted on it, so spec-legal
exec-less activatable entries were invisible. The desktop-entry
spec itself allows `Type=Application` with `DBusActivatable=true`
and no `Exec` at all. The closeout decision: close the §6.1 contract
with an implementation now, no scope cut.

## Decision

1. **launch-core plans activation as pure data; no bus client in the
   core.** `plan_launch` gains a `DBusActivatable` branch (new
   `LaunchRequest` fields `dbus_activatable`, `desktop_id`,
   `action`) that returns `LaunchPlan { dbus: Some(DbusActivation
   { bus_name, action, av, platform_data }), argv: [] }`. The enum
   retrofit of `LaunchPlan` (process vs. bus variants) was considered
   and rejected: it churns every existing construction site for zero
   behavioral gain — an empty argv plus a set `dbus` field carries the
   same invariant ("never exec a bus plan") with less code.
2. **The bus name derives from the desktop ID.** Strip the `.desktop`
   suffix, replace `/` with `.`, then apply the well-known-name rules
   (≥ 2 dot-separated elements, elements start `[A-Za-z_-]` then
   `[A-Za-z0-9_-]`, ≤ 255 chars — mirroring zbus's validator so
   planning and sending can never disagree). A desktop ID that does
   not map (missing, single-element, bad characters) is a visible
   `LaunchPlanError::InvalidBusName` planning failure, never a guess.
3. **The call surface is `Activate` and `ActivateAction` only.**
   Object path `/`, interface `org.freedesktop.Application`
   (per the spec both are fixed for application services). Plain
   activation calls `Activate(a{sv})`; a `[Desktop Action]` calls
   `ActivateAction(s, av, a{sv})` with `av` = the launch's files —
   desktop actions define no parameters of their own, so no files
   means `av` is empty (§6.1 wording). `Open` is deliberately not
   implemented in M1: files for the main entry would need it, and M1
   launches carry no files (the popup has no file argument surface);
   adding `Open` is a one-branch extension when a file launcher
   exists.
4. **platform_data carries exactly one key, and only with a token.**
   `desktop-startup-id`, a string variant, written when — and only
   when — the launch carries an activation token (fresh grant or
   forwarded vault token, the ADR 0006/0007 seam). Without a token
   the key is omitted entirely (§6.1). The value is never logged,
   same rule as `TOKEN_*`/`STARTUP_ID_EXPORTED`: the launcher logs
   `startup-id=len:<n>`/`startup-id=absent` on the request line, the
   harness mock records presence and length.
5. **The `dbus` feature stays default-off (ADR 0007 #3 rule).** The
   dependency closure of a second zbus call site changes nothing the
   §9.2 review already accepted for the name wrapper, but the review
   rule is "any >10% closure growth gets reviewed", so activation
   lives behind the same `dbus` feature. A feature-off binary that
   meets a `DBusActivatable` entry fails visibly:
   `DBUS_ACTIVATE_SKIPPED bus=<name> reason=feature-disabled`, exit
   1 — no automatic `Exec` fallback (§6.1 MVP clause; a silent
   fallback would mask the deployment's missing bus support and
   double-start risk semantics).
6. **One call, 5 s budget, never a retry.** The bus call runs on a
   worker thread (the UI tick never blocks on the bus); the runner
   parks the job `ActivationState`-style and polls it each tick. At
   `METHOD_TIMEOUT = 5 s` without an answer the launch fails visibly
   (`DBUS_ACTIVATE_FAILED reason=timeout`, exit 1) and the worker's
   late answer is dropped — a timeout or unknown result must never be
   retried, because the service may already be starting (double-start
   risk, §6.1). Outcomes: `DBUS_ACTIVATE_OK` (exit 0), failure
   reasons `timeout` / `no-session-bus` / `call-failed` (exit 1).
7. **The harness mock's `#[interface]` struct is glue, not domain
   OOP.** `mock-dbus-app` (built under the feature, `required-
   features = ["dbus"]`) serves `Activate`/`ActivateAction`/`Open`
   at `/`, records value-free evidence lines per call, and `--hang`
   receives-then-never-replies to prove the caller's budget and
   single-call rule. The zbus macro requires a struct + methods; the
   repo's functional rule applies to domain logic, and this struct
   holds no domain state — recorded here as an explicit exemption,
   same as the crate's other binding seams (`wayland.rs` dispatch
   impls, Slint callbacks).

## Consequences

- Exec-less `DBusActivatable` entries become launchable rows: the
  index filter admits rows with `exec` empty only when the entry is
  activatable (`exec 非空 || activatable`); every earlier fixture row
  is untouched (the new fixture sorts last).
- Harness run I proves the four branches: I1 no token → mock records
  `Activate startup-id=absent` + `DBUS_ACTIVATE_OK`; I2 forwarded
  singleton token → `TOKEN_INJECTED source=forwarded` +
  `startup-id=len:20` on both sides; I3 hanging service → exactly
  one recorded call + `reason=timeout` + exit 1 (the no-retry
  proof); I4 feature-off binary → `reason=feature-disabled` + exit 1.
  I1–I3 report NA without the `--features dbus` binary (arg 3) and
  its sibling `mock-dbus-app`; I4 always runs (exit 11 gate).
- launch-core's `LaunchRequest` grows three fields; callers that
  leave them default see the exact pre-T3.6 behavior. The dbus branch
  returns before any Exec handling, so `EmptyExec` never rejects an
  activatable entry and argv stays empty by construction.
- Actions of activatable entries route through `ActivateAction` even
  though they also carry their own `Exec`; per the spec the bus is
  the launch path for such entries (same no-fallback logic as the
  main entry).
- The release artifact (feature-off) still contains the whole
  decision layer (bus-name derivation lives in launch-core and is
  always compiled and unit-tested); only the zbus call is compiled
  out.
