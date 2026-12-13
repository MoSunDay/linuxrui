#!/usr/bin/env bash
# T5.5 fault matrix for the settings write path (m0-settings --save-once
# over config-core atomic saves). No sway needed — every stage drives the
# CLI binary against a private config dir and checks the on-disk truth:
#
#   concurrent        8 parallel --save-once alternating theme; the file
#                     must always be a parseable schema-v2 doc with no
#                     non-empty *.tmp* debris (temp+rename atomicity).
#   enospc            a 256k tmpfs filled to capacity: the save fails
#                     SETTINGS_SAVE_ERR kind=io and the original bytes
#                     are byte-identical (never a truncated file).
#                     Skips with reason=no-mount-privilege when mount(8)
#                     is unavailable in this environment.
#   rename-interrupt  stale .config.toml.tmp* garbage seeded first, then
#                     60 rapid saves with ~25% killed -9 at a random
#                     0..40 ms: every 5th iteration the visible config
#                     must still parse as schema v2.
#   future            schema_version = 99: SETTINGS_SAVE_REFUSED
#                     kind=future, exit 2, sha256 unchanged.
#
# usage: scripts/m3-fault-matrix.sh <settings-bin> <outdir> [stage]
#   stage ∈ {concurrent,enospc,rename-interrupt,future,all} (default all)
# Requires python3 (tomllib); root runs the binary as the unprivileged
# m0run user (same conventions as sway-headless-m3.sh).
set -euo pipefail

BIN=${1:?usage: m3-fault-matrix.sh <settings-bin> <outdir> [stage]}
OUTDIR=${2:?outdir}
STAGE=${3:-all}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")
[ -x "$BIN" ] || { echo "missing binary $BIN" >&2; exit 1; }

FAIL=0
RUN=/tmp/t55-faults-$$
mkdir -p "$RUN"

if [ "$(id -u)" -eq 0 ]; then
  id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run
  chown -R m0run:m0run "$RUN" "$OUTDIR"
  as_user() { runuser -u m0run -- env M0_FONT_SYNC=off "$@"; }
else
  as_user() { M0_FONT_SYNC=off "$@"; }
fi

# One fresh config dir per stage; the save-once path rides --config.
new_dir() { # new_dir <name> -> echoes dir, owned by the run user
  local d="$RUN/$1"
  rm -rf "$d"; mkdir -p "$d/m0"
  [ "$(id -u)" -eq 0 ] && chown -R m0run:m0run "$d"
  echo "$d"
}

# Integrity gate shared by every stage: a strict parse of the canonical
# config-core document (python3.10 here has no tomllib, so this accepts
# ONLY the generator's shape — flat `key = value` with ints/bools/quoted
# strings, single-line arrays, `[a]`/`[a.b]` headers — and rejects
# anything else: truncations, NULs, half-written or foreign bytes).
toml_ok() { # toml_ok <config.toml> -> prints theme, nonzero on any garbage
  python3 - "$1" <<'PY'
import re, sys
try:
    text = open(sys.argv[1], "rb").read().decode("utf-8")
except OSError as e:
    sys.exit(f"read-fail: {e}")
except UnicodeDecodeError as e:
    sys.exit(f"binary-garbage: {e}")
scalar = r'-?\d+|true|false|"[^"\n]*"'
value = re.compile(rf"^(?:{scalar}|\[\s*(?:{scalar}(?:\s*,\s*{scalar})*\s*)?\])$")
section = re.compile(r"^\[([A-Za-z0-9_.]+)\]$")
table, cur = {}, None
for n, line in enumerate(text.splitlines(), 1):
    s = line.strip()
    if not s:
        continue
    m = section.match(s)
    if m:
        cur = m.group(1)
        continue
    m = re.match(r"^([A-Za-z0-9_]+) = (.+)$", s)
    if not m or not value.match(m.group(2)):
        sys.exit(f"parse-fail line {n}: {line!r}")
    table[f"{cur}.{m.group(1)}" if cur else m.group(1)] = m.group(2)
schema = table.get("schema_version")
if schema != "3":
    sys.exit(f"schema_version={schema}")
theme = table.get("appearance.theme", "?").strip('"')
if theme not in ("light", "dark", "auto"):
    sys.exit(f"theme={theme}")
print(theme)
PY
}

verdict() { # verdict <stage> <verdict> <detail...>
  echo "stage=$1 verdict=$2 $3" | tee -a "$OUTDIR/summary.txt"
  [ "$2" = pass ] || [ "$2" = skip ] || FAIL=1
}

# ------------------------------------------------------------ concurrent ---
stage_concurrent() {
  local d; d=$(new_dir concurrent); local cfg="$d/m0/config.toml" log="$OUTDIR/stage-concurrent.log"
  : > "$log"
  local pids=() i
  for i in $(seq 1 8); do
    local t=light; [ $((i % 2)) -eq 0 ] && t=dark
    as_user "$BIN" --save-once --config "$cfg" --set "theme=$t" \
      >>"$log" 2>&1 &
    pids+=($!)
  done
  local ok=0 err=0
  for p in "${pids[@]}"; do wait "$p" && ok=$((ok+1)) || err=$((err+1)); done

  local checks="ok=$ok err=$err" v=pass why=""
  local theme
  if theme=$(toml_ok "$cfg" 2>>"$log"); then
    checks="$checks schema=3 theme=$theme"
  else
    v=fail; why=" file=unparseable"
  fi
  case "$theme" in light|dark) ;; *) [ "$v" = pass ] && { v=fail; why=" theme=unexpected"; };; esac
  local debris
  debris=$(find "$d/m0" -name '*.tmp*' -size +0 2>/dev/null | wc -l)
  checks="$checks tmp_debris=$debris"
  [ "$debris" -eq 0 ] || { v=fail; why="$why tmp_leftover=$debris"; }
  verdict concurrent "$v" "writers=8 $checks$why"
}

# --------------------------------------------------------------- enospc ---
stage_enospc() {
  local d; d=$(new_dir enospc); local mnt="$RUN/enospc-mnt" log="$OUTDIR/stage-enospc.log"
  mkdir -p "$mnt"
  if ! mount -t tmpfs -o size=256k tmpfs "$mnt" >>"$log" 2>&1; then
    verdict enospc skip "reason=no-mount-privilege mount=failed"
    return
  fi
  [ "$(id -u)" -eq 0 ] && chown -R m0run:m0run "$mnt"
  local cfg="$mnt/config.toml" out
  # Baseline save + filler until the fs is full (dd's last block hits
  # ENOSPC — that exit is the "full" signal, the earlier blocks stay).
  as_user "$BIN" --save-once --config "$cfg" --set theme=dark >>"$log" 2>&1
  local n=0
  while as_user dd if=/dev/zero "of=$mnt/filler-$n" bs=64k count=4 >>"$log" 2>&1; do
    n=$((n + 1)); [ "$n" -ge 64 ] && break
  done
  local fillers
  fillers=$(find "$mnt" -maxdepth 1 -name 'filler-*' | wc -l)
  local sha_before
  sha_before=$(sha256sum "$cfg" | cut -d' ' -f1)
  set +e
  out=$(as_user "$BIN" --save-once --config "$cfg" --set theme=light 2>&1)
  local rc=$?
  set -e
  echo "exit=$rc out=$out" >> "$log"
  local sha_after
  sha_after=$(sha256sum "$cfg" | cut -d' ' -f1)

  local v=pass why=""
  [ "$rc" -ne 0 ] || { v=fail; why="$why exit=0"; }
  grep -q "SETTINGS_SAVE_ERR kind=io" <<<"$out" || { v=fail; why="$why token=missing"; }
  [ "$sha_before" = "$sha_after" ] || { v=fail; why="$why bytes=changed"; }
  # Filler files only: a failed save must leave no temp debris of its own.
  local debris
  debris=$(find "$mnt" -maxdepth 1 -name '*.tmp*' -size +0 2>/dev/null | wc -l)
  [ "$debris" -eq 0 ] || { v=fail; why="$why tmp_leftover=$debris"; }
  verdict enospc "$v" "fillers=$fillers exit=$rc bytes=$([ "$sha_before" = "$sha_after" ] && echo same || echo CHANGED) tmp_debris=$debris$why"
  umount "$mnt" || true
}

# ----------------------------------------------------- rename-interrupt ---
stage_rename_interrupt() {
  local d; d=$(new_dir rename); local cfg="$d/m0/config.toml" log="$OUTDIR/stage-rename-interrupt.log"
  # Stale debris from "previous crashed writers": a garbage temp file and
  # the collision-retry path shape (pid dir / attempt file) with garbage.
  printf 'GARBAGE not toml \x00\x01' > "$d/m0/.config.toml.tmp.99999"
  mkdir -p "$d/m0/.config.toml.tmp.99998"
  printf 'half-writ' > "$d/m0/.config.toml.tmp.99998/1"
  as_user "$BIN" --save-once --config "$cfg" --set theme=dark >>"$log" 2>&1

  # The kill must land on the writer itself. runuser forks a child, so a
  # kill of the wrapper orphans the real process; setpriv execs directly
  # and $! is the binary (plain exec already, when not root).
  # A full save lives ~6 ms on this host while bash's cheapest timer
  # (sleep / read -t) costs ~6 ms itself, so a plain 0..40 ms timer kill
  # almost always whiffs — each kill iteration therefore flips a coin:
  #   timer  : sleep random 0..40 ms, then SIGKILL (spec letter; a
  #            finished writer is a whiff, counted as raced)
  #   window : no-fork spin on the temp-file glob, SIGKILL the instant a
  #            non-empty sibling temp exists — mid write_all/fsync, i.e.
  #            exactly the crash point temp+rename must survive
  local launch=()
  if [ "$(id -u)" -eq 0 ]; then
    launch=(setpriv --reuid=m0run --regid=m0run --init-groups --)
  fi
  local killed=0 lived=0 raced=0 bad=0 i t ms hit
  for i in $(seq 1 60); do
    t=light; [ $((i % 2)) -eq 0 ] && t=dark
    M0_FONT_SYNC=off "${launch[@]}" "$BIN" --save-once --config "$cfg" --set "theme=$t" >>"$log" 2>&1 &
    local p=$!
    if [ $((RANDOM % 4)) -eq 0 ]; then
      if [ $((RANDOM % 2)) -eq 0 ]; then
        ms=$((RANDOM % 41))
        sleep "$(printf '0.%03d' "$ms")"
        if kill -9 "$p" 2>/dev/null; then
          killed=$((killed + 1))
        else
          raced=$((raced + 1)) # writer finished inside the delay window
        fi
      else
        # Spin on THIS writer's pid-keyed temp (stale debris from earlier
        # kills must not fool the spin into an instant kill).
        hit=no
        for _ in $(seq 1 2000); do
          if [ -s "$d/m0/.config.toml.tmp.$p" ] || [ -s "$d/m0/.config.toml.tmp.$p/1" ]; then
            kill -9 "$p" 2>/dev/null && hit=yes
            break
          fi
          kill -0 "$p" 2>/dev/null || break
        done
        if [ "$hit" = yes ]; then
          killed=$((killed + 1))
        else
          raced=$((raced + 1)) # temp window flew by before the spin caught it
        fi
      fi
      wait "$p" 2>/dev/null || true
    else
      if wait "$p"; then lived=$((lived + 1)); else bad=$((bad + 1)); fi
    fi
    # The visible file must ALWAYS be a complete schema-v2 document.
    if [ $((i % 5)) -eq 0 ]; then
      toml_ok "$cfg" >>"$log" 2>&1 || { bad=$((bad + 1)); echo "iter=$i file=broken" >>"$log"; }
    fi
  done
  local final
  final=$(toml_ok "$cfg" >/dev/null 2>>"$log" && echo ok || echo broken)
  local v=pass
  [ "$bad" -eq 0 ] && [ "$final" = ok ] || v=fail
  verdict rename-interrupt "$v" "saves=60 killed=$killed completed=$lived raced=$raced integrity_failures=$bad final=$final"
}

# -------------------------------------------------------------- future ---
stage_future() {
  local d; d=$(new_dir future); local cfg="$d/m0/config.toml" log="$OUTDIR/stage-future.log"
  printf 'schema_version = 99\n[appearance]\ntheme = "dark"\n' > "$cfg"
  local sha_before
  sha_before=$(sha256sum "$cfg" | cut -d' ' -f1)
  local out rc=0
  set +e
  out=$(as_user "$BIN" --save-once --config "$cfg" --set theme=light 2>&1) || rc=$?
  set -e
  echo "exit=$rc out=$out" >> "$log"
  local sha_after
  sha_after=$(sha256sum "$cfg" | cut -d' ' -f1)

  local v=pass why=""
  [ "$rc" -eq 2 ] || { v=fail; why="$why exit=$rc"; }
  grep -q "SETTINGS_SAVE_REFUSED kind=future" <<<"$out" || { v=fail; why="$why token=missing"; }
  [ "$sha_before" = "$sha_after" ] || { v=fail; why="$why bytes=changed"; }
  verdict future "$v" "exit=$rc bytes=$([ "$sha_before" = "$sha_after" ] && echo same || echo CHANGED)$why"
}

case "$STAGE" in
  concurrent)        stage_concurrent ;;
  enospc)            stage_enospc ;;
  rename-interrupt)  stage_rename_interrupt ;;
  future)            stage_future ;;
  all) stage_concurrent; stage_enospc; stage_rename_interrupt; stage_future ;;
  *) echo "unknown stage '$STAGE' (concurrent|enospc|rename-interrupt|future|all)" >&2; exit 2 ;;
esac

rm -rf "$RUN"
if [ "$FAIL" -ne 0 ]; then
  echo "FAULT-MATRIX FAIL (see $OUTDIR/summary.txt)" >&2
  exit 1
fi
echo "FAULT-MATRIX PASS"
