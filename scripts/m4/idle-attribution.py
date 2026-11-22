#!/usr/bin/env python3
"""Post-hoc wakeup attribution for the M4 §9.2 idle row (fixed VM).

Consumes the artifacts m4-idle-600.sh leaves in <outdir>:
  perf-script.txt  `perf script -i perf.data --header` dump
  tid-map.txt      lines "<tid> <tgid>" for the panel task group
  window.txt       "window_s <seconds>"
and writes:
  wakeups-summary.txt  totals + rate + budget verdict (plan §9.2 <=2/s)
  attribution.txt      waker breakdown, per-thread split, cadence check
                       (外部事件 vs 周期 UI 分开报告)

Pure functions only; exits 0 even on FAIL verdicts (grading is the
harness's job). Usage: idle-attribution.py <outdir> <tgid>
"""
import re
import sys
from collections import Counter

WAKING_RE = re.compile(r"sched:sched_waking:\s+comm=(\S+)\s+pid=(\d+)")
PREFIX_RE = re.compile(
    r"^(?P<comm>.+?)\s+(?P<pid>\d+)\s+\[\d+\]\s+(?P<ts>\d+\.\d+):"
)
BUDGET_HZ = 2.0


def read_tids(tid_map_path, tgid):
    """tid-map lines '<tid> <tgid>' -> set of tids belonging to tgid."""
    tids = set()
    for line in open(tid_map_path):
        f = line.split()
        if len(f) >= 2 and f[1] == str(tgid):
            tids.add(f[0])
    return tids


def parse_wakings(perf_script_path):
    """Yield (waker_comm, waker_pid, target_pid, ts) tuples."""
    out = []
    for line in open(perf_script_path, errors="replace"):
        m = WAKING_RE.search(line)
        if not m:
            continue
        p = PREFIX_RE.match(line)
        if not p:
            continue
        out.append((p.group("comm").strip(), p.group("pid"), m.group(2), float(p.group("ts"))))
    return out


def classify_waker(comm, pid, tgid, target_pid):
    """Bucket a waker: self / idle-timer / compositor / bus / other."""
    if pid == target_pid or (comm.startswith("m0-") and pid != "0"):
        return "self-or-m0 (timer/periodic UI)"
    if comm.startswith("swapper"):
        return "swapper (idle CPU timer)"
    if comm.startswith("sway"):
        return "sway (compositor/frame events)"
    if "dbus" in comm:
        return "dbus-daemon (bus traffic)"
    if comm.startswith("m2-"):
        return "m2 helper (test item)"
    return "other"


def build_report(wakings, tids, window_s, tgid):
    """Return (summary_lines, attribution_lines) for the capture."""
    targets = [w for w in wakings if w[2] in tids]
    n = len(targets)
    rate = n / window_s if window_s else 0.0
    verdict = "PASS" if rate <= BUDGET_HZ else "FAIL"

    per_tid = Counter(w[2] for w in targets)
    per_waker = Counter((classify_waker(w[0], w[1], tgid, w[2]), w[0], w[1]) for w in targets)

    summary = [
        f"wakeup_events_{int(window_s)}s {n}",
        f"rate_hz {rate:.3f}",
        f"budget {BUDGET_HZ:.3f} hz avg",
        f"verdict {verdict}",
    ]

    att = [
        f"window_s {window_s}",
        f"target_tgid {tgid} tids {sorted(tids, key=int)}",
        "",
        "-- wakeups by waker (外部事件 vs 周期 UI 分开报告)",
        f"{'count':>8} {'rate/s':>8}  bucket / waker comm pid",
    ]
    for (bucket, comm, pid), c in per_waker.most_common():
        att.append(f"{c:>8} {c / window_s:>8.3f}  {bucket} / {comm} {pid}")
    att += ["", "-- wakeups by target tid"]
    for tid, c in per_tid.most_common():
        att.append(f"tid {tid}: {c} ({c / window_s:.3f}/s)")

    # cadence check on the hottest target tid: dominant inter-arrival gap
    hottest = per_tid.most_common(1)[0][0] if per_tid else None
    if hottest:
        ts = sorted(w[3] for w in targets if w[2] == hottest)
        gaps = Counter(round(b - a, 1) for a, b in zip(ts, ts[1:]) if b - a < 10)
        att += ["", f"-- inter-arrival histogram (top) for tid {hottest}"]
        for gap, c in gaps.most_common(6):
            att.append(f"gap {gap:>5}s x{c}")
    return summary, att


def main():
    outdir, tgid = sys.argv[1], sys.argv[2]
    window_s = float(open(f"{outdir}/window.txt").read().split()[1])
    tids = read_tids(f"{outdir}/tid-map.txt", tgid)
    wakings = parse_wakings(f"{outdir}/perf-script.txt")
    summary, att = build_report(wakings, tids, window_s, tgid)
    open(f"{outdir}/wakeups-summary.txt", "w").write("\n".join(summary) + "\n")
    open(f"{outdir}/attribution.txt", "w").write("\n".join(att) + "\n")
    print("\n".join(summary))
    print("\n".join(att))


if __name__ == "__main__":
    main()
