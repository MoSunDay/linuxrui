#!/usr/bin/env python3
"""Print sway -t get_tree as an indented one-line-per-node listing."""
import json
import sys


def walk(n, d=0):
    r = n["rect"]
    print("  " * d + f"{n['type']:<9} name={str(n.get('name')):<22} app_id={str(n.get('app_id')):<14} "
          f"pid={n.get('pid')} visible={n.get('visible')} layer={n.get('layer')} "
          f"rect={r['x']},{r['y']},{r['width']}x{r['height']}")
    for c in n.get("nodes", []) + n.get("floating_nodes", []):
        walk(c, d + 1)


walk(json.load(sys.stdin))
