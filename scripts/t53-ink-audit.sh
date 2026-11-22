#!/usr/bin/env bash
# T5.3 text-core ink audit harness (ADR 0010): shape latin + zh strings
# through the pure fontdb + ab_glyph stack against the host NotoSansCJK
# collection, capture the .pgm compositions and the log-stable TEXT_INK
# lines, and gate on ink density (CJK strokes are denser than latin at
# the same px; the floors catch both "rendered nothing" and "all tofu").
#
# usage: t53-ink-audit.sh [outdir] [binary]
#   outdir  default docs/evidence/0017-t53-text-core (created)
#   binary  default $ROOT/target/release/text-ink-audit, falling back to
#           $CARGO_TARGET_DIR/release/text-ink-audit; built if missing
set -u

ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUTDIR=${1:-$ROOT/docs/evidence/0017-t53-text-core}
BIN_ARG=${2:-}
FONT=/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc

mkdir -p "$OUTDIR"

# Locate or build the audit binary (offline).
find_bin() {
  local cands=(
    "$BIN_ARG"
    "$ROOT/target/release/text-ink-audit"
    "${CARGO_TARGET_DIR:-/data/caches/opencoder-target}/release/text-ink-audit"
  )
  local c
  for c in "${cands[@]}"; do
    [ -n "$c" ] && [ -x "$c" ] && { printf '%s' "$c"; return 0; }
  done
  return 1
}

BIN=$(find_bin) || BIN=""
if [ -z "$BIN" ]; then
  echo "building text-ink-audit (cargo build --offline --release -p text-core)"
  (cd "$ROOT" && cargo build --offline --release -p text-core) || exit 1
  BIN=$(find_bin) || {
    echo "FAIL: text-ink-audit binary not found after build" >&2
    exit 1
  }
fi

if [ ! -r "$FONT" ]; then
  echo "verdict=fail reason=missing-font $FONT" | tee "$OUTDIR/verdict.txt"
  exit 1
fi

run() { # run <name> <text> → writes <name>.pgm + <name>.stdout.txt
  local name=$1 text=$2
  (cd "$OUTDIR" && "$BIN" -o "$name.pgm" "$FONT" -- "$text") \
    >"$OUTDIR/$name.stdout.txt" 2>"$OUTDIR/$name.stderr.txt"
  cat "$OUTDIR/$name.stdout.txt"
}

run latin "M0 PANEL 09:41" | tee "$OUTDIR/latin.line"
run zh "设置 09:41" | tee "$OUTDIR/zh.line"

# Parse TEXT_INK width=.. height=.. glyphs=.. ink=..
parse() { sed -n "s/.*TEXT_INK.*[[:space:]]$1=\([0-9]*\).*/\1/p" | head -1; }
latin_glyphs=$(parse glyphs <"$OUTDIR/latin.line")
latin_ink=$(parse ink <"$OUTDIR/latin.line")
zh_glyphs=$(parse glyphs <"$OUTDIR/zh.line")
zh_ink=$(parse ink <"$OUTDIR/zh.line")

echo "latin: glyphs=$latin_glyphs ink=$latin_ink"
echo "zh:    glyphs=$zh_glyphs ink=$zh_ink"

fail=0
check() { # check <ok> <label>
  if [ "$1" = 0 ]; then echo "verdict=pass $2"; else echo "verdict=fail $2"; fail=1; fi
}

# zh "设置 09:41" = 2 CJK + " 09:41" → ≥6 non-blank glyphs, ≥2 of them CJK;
# floors: latin ink > 100, zh ink > 200 (measured: 425 / 321 at 16px).
[ "${zh_glyphs:-0}" -ge 2 ]; check $? "zh_glyphs>=2 (got ${zh_glyphs:-unset})"
[ "${latin_ink:-0}" -gt 100 ]; check $? "latin_ink>100 (got ${latin_ink:-unset})"
[ "${zh_ink:-0}" -gt 200 ]; check $? "zh_ink>200 (got ${zh_ink:-unset})"
[ "${zh_ink:-0}" -gt $((latin_ink / 2)) ]; \
  check $? "zh_ink>latin_ink/2 (got ${zh_ink:-unset} vs ${latin_ink:-unset})"

{
  echo "binary=$BIN font=$FONT"
  echo "latin: glyphs=$latin_glyphs ink=$latin_ink"
  echo "zh:    glyphs=$zh_glyphs ink=$zh_ink"
} >"$OUTDIR/verdict.txt"
if [ "$fail" -eq 0 ]; then
  echo "verdict=pass" | tee -a "$OUTDIR/verdict.txt"
else
  echo "verdict=fail" | tee -a "$OUTDIR/verdict.txt"
fi
exit "$fail"
