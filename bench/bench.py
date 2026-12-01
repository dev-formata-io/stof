#!/usr/bin/env python3
"""Runs each benchmark in Stof and Lua 5.4 (same work, idiomatic code in each), and prints the median time of
each and how many times slower Stof is. Only the work is timed: not process start, and not parsing (shown apart)."""
import subprocess, statistics, sys, glob, os
runs = int(sys.argv[1]) if len(sys.argv) > 1 else 3
here = os.path.dirname(os.path.abspath(__file__))
print(f"| benchmark | Stof (ms) | Lua 5.4 (ms) | Stof / Lua | Stof parse (ms) |")
print(f"|---|---:|---:|---:|---:|")
for path in sorted(glob.glob(f"{here}/stof/*.stof")):
    name = os.path.basename(path)[:-5]
    s = subprocess.run([f"{here}/target/release/stof-bench", path, str(runs)], capture_output=True, text=True).stdout
    l = subprocess.run(["lua5.4", f"{here}/lua/run.lua", f"{here}/lua/{name}.lua", str(runs)], capture_output=True, text=True).stdout
    st = statistics.median(float(x) for x in s.split("|")[0].split())
    lt = statistics.median(float(x) for x in l.split("|")[0].split())
    sres, lres = s.split("|")[1].strip(), l.split("|")[1].strip()
    same = lres in sres
    parse = s.split("parse")[1].strip()
    print(f"| {name} | {st:.1f} | {lt:.1f} | {st/lt:.0f}x | {parse} |" + ("" if same else f" MISMATCH {sres} vs {lres}"))
