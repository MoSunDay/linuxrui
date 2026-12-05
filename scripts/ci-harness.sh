#!/usr/bin/env bash
# CI harness driver for the T6.3 headless groups (plan §10.2). The single
# place that knows the argument lists of the sway-headless-*.sh /
# m3-fault-matrix / t53-ink-audit / t54-settings scripts, so ci.yml never
# loops over `scripts/sway-headless-*.sh` bare again: every one of them takes
# <binary> <outdir> (m2: <segment> <panel> <client> <outdir> [extra-bin];
# m3/t54: <binary> <outdir> all) and aborts on `${1:?usage}` without them.
#
# Usage: scripts/ci-harness.sh <debug-bin-dir> <outdir> [group ...]
#   debug-bin-dir  products of `cargo build --workspace --locked --bins`
#   outdir         writable by the invoking user; one <group>/ dir plus
#                  <group>.log per group, verdicts.txt for the whole run
#   group ...      any subset of the 11 (default: all)
#
# Run as the unprivileged session user, exactly like the GitHub runner: as
# root the shell's `> log` redirects create root-owned files that the m0run
# delegate cannot write (evidence 0025 host-harness/driver.sh).
# Requires sway, swaymsg, grim, dbus-run-session, python3 with PIL, bc (the
# launcher script's sleep_until arithmetic) and the Noto Sans CJK collection
# for t53-ink (debian/ubuntu: sway grim python3-pil dbus bc fonts-noto-cjk).
# Exit: 0 only when every requested group exits 0, 1 on a failed/unknown
# group, 2 on preflight failure.
set -u

ROOT=$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd)
USAGE='usage: ci-harness.sh <debug-bin-dir> <outdir> [group ...]'
BIN_DIR=${1:?$USAGE}
OUTDIR=${2:?$USAGE}
shift 2
# Relative paths are resolved against the caller's cwd, not readlink -f (which
# needs every parent to exist and would silently yield an empty BIN_DIR).
[[ $BIN_DIR == /* ]] || BIN_DIR=$PWD/$BIN_DIR
[[ $OUTDIR == /* ]] || OUTDIR=$PWD/$OUTDIR
mkdir -p "$OUTDIR" || exit 2
OUTDIR=$(readlink -f "$OUTDIR")
[ -w "$OUTDIR" ] || { echo "outdir $OUTDIR not writable by $(id -un)" >&2; exit 2; }

WANTED=${*:-run panel m2-tasklist m2-sni m2-menu m2-notify launcher m3 fault-matrix t53-ink t54}
FONT=/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc

# --- preflight: one list of what is missing instead of 11 opaque group logs
MISSING=()
for b in m0-prototype m0-panel m0-launcher m0-settings m2-toplevel-client \
         m2-sni-item m2-notify-client m2-cursor text-ink-audit; do
  [ -x "$BIN_DIR/$b" ] || MISSING+=("binary $BIN_DIR/$b")
done
for t in sway swaymsg grim dbus-run-session python3 bc; do
  command -v "$t" >/dev/null 2>&1 || MISSING+=("tool $t")
done
python3 -c 'import PIL' >/dev/null 2>&1 || MISSING+=("python3 module PIL (python3-pil)")
[ -r "$FONT" ] || MISSING+=("font $FONT (fonts-noto-cjk)")
if (( ${#MISSING[@]} )); then
  printf 'ci-harness preflight missing:\n  %s\n' "${MISSING[@]}" >&2
  exit 2
fi

FAILED=()
run_group() { # run_group <name> <script> [args...] -> <outdir>/<name>.log
  local name=$1 script=$2 rc
  shift 2
  echo "=== $name $(date +%T)"
  mkdir -p "$OUTDIR/$name"
  bash "$ROOT/scripts/$script" "$@" >"$OUTDIR/$name.log" 2>&1
  rc=$?
  echo "$name EXIT=$rc" | tee -a "$OUTDIR/verdicts.txt"
  (( rc == 0 )) || FAILED+=("$name")
}

for g in $WANTED; do
  case $g in
    run)          run_group run          sway-headless-run.sh "$BIN_DIR/m0-prototype" "$OUTDIR/run";;
    panel)        run_group panel        sway-headless-panel.sh "$BIN_DIR/m0-panel" "$OUTDIR/panel";;
    m2-tasklist)  run_group m2-tasklist  sway-headless-m2.sh tasklist "$BIN_DIR/m0-panel" "$BIN_DIR/m2-toplevel-client" "$OUTDIR/m2-tasklist";;
    m2-sni)       run_group m2-sni       sway-headless-m2.sh sni "$BIN_DIR/m0-panel" "$BIN_DIR/m2-toplevel-client" "$OUTDIR/m2-sni" "$BIN_DIR/m2-sni-item";;
    m2-menu)      run_group m2-menu      sway-headless-m2.sh menu "$BIN_DIR/m0-panel" "$BIN_DIR/m2-toplevel-client" "$OUTDIR/m2-menu" "$BIN_DIR/m2-sni-item";;
    m2-notify)    run_group m2-notify    sway-headless-m2.sh notify "$BIN_DIR/m0-panel" "$BIN_DIR/m2-toplevel-client" "$OUTDIR/m2-notify" "$BIN_DIR/m2-notify-client";;
    launcher)     run_group launcher     sway-headless-launcher.sh "$BIN_DIR/m0-launcher" "$OUTDIR/launcher";;
    m3)           run_group m3           sway-headless-m3.sh "$BIN_DIR/m0-panel" "$OUTDIR/m3" all;;
    fault-matrix) run_group fault-matrix m3-fault-matrix.sh "$BIN_DIR/m0-settings" "$OUTDIR/fault-matrix" all;;
    t53-ink)      run_group t53-ink      t53-ink-audit.sh "$OUTDIR/t53-ink" "$BIN_DIR/text-ink-audit";;
    t54)          run_group t54          t54-settings.sh "$BIN_DIR/m0-settings" "$OUTDIR/t54" all;;
    *)            echo "unknown group $g (expected: run panel m2-tasklist m2-sni m2-menu m2-notify launcher m3 fault-matrix t53-ink t54)" >&2
                  FAILED+=("$g");;
  esac
done

N=$(wc -w <<<"$WANTED")
if (( ${#FAILED[@]} )); then
  echo "HARNESS FAIL: ${#FAILED[@]}/${N} group(s): ${FAILED[*]}" | tee -a "$OUTDIR/verdicts.txt"
  exit 1
fi
echo "HARNESS PASS: $N/$N groups ($(date +%T))" | tee -a "$OUTDIR/verdicts.txt"
