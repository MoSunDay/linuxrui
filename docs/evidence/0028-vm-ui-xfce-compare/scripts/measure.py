#!/usr/bin/env python3
"""Idle resource sample of systemd system units (the processes in their cgroups).

usage: sudo python3 measure.py <label> <seconds> <unit> [<unit>...]  (root: smaps_rollup)

Per process: comm, threads, Pss (smaps_rollup, kB), Rss, CPU% of one core
(/proc/pid/stat utime+stime delta / CLK_TCK / elapsed) and context switches/s
(/proc/pid/status voluntary+nonvoluntary delta / elapsed).
Totals: PSS sum, RSS sum, procs, threads, CPU%, ctxt/s.
Writes measure-<label>.txt / measure-<label>.json next to this file.
"""
import json
import os
import sys
import time

HZ = os.sysconf("SC_CLK_TCK")
KEYS = ("Rss", "Pss", "Pss_Anonymous", "Pss_File", "Private_Dirty", "Swap")


def unit_pids(units):
    pids = set()
    for u in units:
        # a unit name resolves under system.slice; an absolute cgroup path is used as-is
        path = u if u.startswith("/") else f"/sys/fs/cgroup/system.slice/{u}.service/cgroup.procs"
        try:
            with open(path) as f:
                pids.update(int(x) for x in f.read().split())
        except FileNotFoundError:
            print(f"WARN: no cgroup.procs for unit {u}", file=sys.stderr)
    return sorted(pids)


def snap(pid):
    try:
        with open(f"/proc/{pid}/stat") as f:
            s = f.read()
        rest = s[s.rindex(")") + 2:].split()
        d = {
            "pid": pid,
            "comm": s[s.index("(") + 1:s.rindex(")")],
            "state": rest[0],
            "ppid": int(rest[1]),
            "utime": int(rest[11]),
            "stime": int(rest[12]),
            "threads": int(rest[17]),
        }
        with open(f"/proc/{pid}/smaps_rollup") as f:
            for line in f:
                k, _, v = line.partition(":")
                if k in KEYS:
                    d[k] = int(v.split()[0])
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                k, _, v = line.partition(":")
                if k in ("voluntary_ctxt_switches", "nonvoluntary_ctxt_switches"):
                    d[k] = int(v)
        return d
    except (FileNotFoundError, ProcessLookupError, PermissionError):
        return None


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    label, secs, units = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
    out = os.path.dirname(os.path.abspath(__file__))
    t0 = time.monotonic()
    a = {p: s for p in unit_pids(units) if (s := snap(p))}
    time.sleep(secs)
    t1 = time.monotonic()
    b = {p: s for p in unit_pids(units) if (s := snap(p))}
    dt = t1 - t0
    rows = []
    for pid in sorted(set(a) & set(b), key=lambda p: (-b[p].get("Pss", 0), p)):
        x, y = a[pid], b[pid]
        cpu = (y["utime"] - x["utime"] + y["stime"] - x["stime"]) / HZ / dt * 100
        cs = (y["voluntary_ctxt_switches"] - x["voluntary_ctxt_switches"]
              + y["nonvoluntary_ctxt_switches"] - x["nonvoluntary_ctxt_switches"]) / dt
        rows.append({
            "pid": pid, "comm": y["comm"], "threads": y["threads"],
            "pss_kb": y.get("Pss", 0), "rss_kb": y.get("Rss", 0),
            "cpu_pct": round(cpu, 3), "ctxt_per_s": round(cs, 2),
        })
    tot = {
        "label": label, "units": units, "elapsed_s": round(dt, 2), "clk_tck": HZ,
        "procs": len(rows), "threads": sum(r["threads"] for r in rows),
        "pss_kb": sum(r["pss_kb"] for r in rows),
        "rss_kb": sum(r["rss_kb"] for r in rows),
        "cpu_pct": round(sum(r["cpu_pct"] for r in rows), 3),
        "ctxt_per_s": round(sum(r["ctxt_per_s"] for r in rows), 2),
        "exited_during": [a[p]["comm"] for p in sorted(set(a) - set(b))],
        "started_during": [b[p]["comm"] for p in sorted(set(b) - set(a))],
        "rows": rows,
    }
    lines = [
        f"label={label} units={','.join(units)} elapsed={tot['elapsed_s']}s clk_tck={HZ}",
        f"{'comm':<16}{'pid':>7}{'threads':>9}{'PSS_kB':>9}{'RSS_kB':>9}{'CPU%1core':>11}{'ctxt/s':>9}",
    ]
    for r in rows:
        lines.append(f"{r['comm']:<16}{r['pid']:>7}{r['threads']:>9}{r['pss_kb']:>9}{r['rss_kb']:>9}"
                     f"{r['cpu_pct']:>11.3f}{r['ctxt_per_s']:>9.2f}")
    lines.append(
        f"TOTAL procs={tot['procs']} threads={tot['threads']} PSS_kB={tot['pss_kb']} RSS_kB={tot['rss_kb']} "
        f"CPU%1core={tot['cpu_pct']:.3f} ctxt/s={tot['ctxt_per_s']:.2f}")
    lines.append(f"exited_during={tot['exited_during']} started_during={tot['started_during']}")
    text = "\n".join(lines) + "\n"
    sys.stdout.write(text)
    with open(os.path.join(out, f"measure-{label}.txt"), "w") as f:
        f.write(text)
    with open(os.path.join(out, f"measure-{label}.json"), "w") as f:
        json.dump(tot, f, indent=1)
        f.write("\n")


if __name__ == "__main__":
    main()
