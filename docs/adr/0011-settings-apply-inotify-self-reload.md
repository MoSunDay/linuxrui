# ADR 0011: settings apply loop = inotify self-reload (no daemon, no new bus face)

- status: accepted (T5.5, 2026-11-22)
- supersedes: none (closes the apply half of ADR 0007 #2's "no settings daemon" stance)
- evidence: `docs/evidence/0020-t55-apply-loop-faults/`, `docs/verification/2026-11-22-t55-apply-loop-faults.md`

## Context

T5.4 gave settings an editable schema-v2 file with atomic saves
(temp + fsync + rename). What closes the loop is the *apply* side: the
plan's §5.4 wording ("配置生效") admits several mechanisms. The obvious
candidates:

1. **A settings daemon** that owns the file and pushes changes over a
   bus — a second resident process, a new failure domain, and exactly
   what ADR 0007 #2 ruled out for M3.
2. **A new DBus interface** (org.freedesktop.DBus.Properties style) on
   m0-panel/m0-launcher — one more protocol face per binary, more
   generated bindings, and it does not serve the save-once CLI or any
   future non-dbus editor.
3. **Self-reload**: every long-lived component watches the config file
   itself and re-runs the same `config-core::load` it runs at startup.

Config is already the single source of truth at startup; the file save
is already atomic. Mechanism 3 re-uses both with zero new faces.

## Decision

1. **Apply = self-reload via inotify** (`config-core::watch`, one
   `Watcher` per component, polled from the existing event tick — no
   threads, no channels). The watcher covers **both** the file
   (`IN_CLOSE_WRITE|IN_DELETE_SELF|IN_MOVE_SELF`) and the parent
   directory (`IN_MOVED_TO|IN_CREATE` filtered by file name): the
   atomic save replaces the inode, so the dir event is the main signal
   and re-arms the file watch after each rename-over.
2. **Bursty writers coalesce**: events inside a 120 ms window
   (`COALESCE_WINDOW`) collapse into one reload via the pure
   `coalesce_step` — the harness's 8-way concurrent-save stage would
   otherwise reload 8 times.
3. **Broken files never break the session**: a reload that fails to
   load keeps the current runtime untouched and logs
   `CONFIG_RELOAD_ERR kind=<fallback_kind>` (same kinds as
   `CONFIG_FALLBACK`). A future-version file is read-only everywhere —
   the save side refuses (`SETTINGS_SAVE_REFUSED`), the load side
   degrades.
4. **Panel geometry is applied live** where the layer protocol allows
   (anchor edge, exclusive zone, size) through the existing
   configure/`apply_pending` path; `CONFIG_RELOADED` remains the single
   success token (`theme=<t> hour12=<0|1>` for the panel, `theme=<t>`
   for the launcher, whose Slint UI is animation-free — no fake
   "applied" tokens).

## Consequences

- **Rejected**: a settings daemon (new resident process for zero
  function), a DBus Properties face (protocol surface without a
  second consumer), and SIGHUP-style reload (invisible to Wayland
  clients launched by a launcher, not desktop-grade).
- Cost: one inotify fd per watcher (panel, launcher, plus settings'
  own diagnostics view) — trivially inside budget — and `libc` pinned
  exactly (`=0.2.191`, already vendored; `Cargo.lock` grew by one line).
- A missing config file is fine (dir watch sees the first save); a
  missing parent dir is a startup error for the watcher only — the
  component still runs on defaults.
- NFS/odd filesystems without reliable inotify are out of M3 scope; a
  poll fallback is future work behind the same `poll_change` call.
- The fault matrix (`scripts/m3-fault-matrix.sh`: concurrent saves,
  ENOSPC, rename-interrupt, future-refusal) is now the standing
  regression harness for the write side.
