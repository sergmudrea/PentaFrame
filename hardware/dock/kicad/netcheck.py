#!/usr/bin/env python3
"""Checks a KiCad netlist: no net with a single pin, and prints the size of the design."""
import sys
from schgen import parse

t = parse(open(sys.argv[1]).read())[0]
nets = [e for e in t if e[0] == "nets"][0][1:]
bad = []
for n in nets:
    name = [x for x in n if x[0] == "name"][0][1].strip('"')
    nodes = [x for x in n if x[0] == "node"]
    if len(nodes) < 2 and not name.startswith("unconnected"):
        bad.append(name + " " + " ".join([y for y in x if y[0] == "ref"][0][1].strip('"') for x in nodes))
comps = [e for e in t if e[0] == "components"][0][1:]
print(f"{sys.argv[1]}: {len(comps)} parts, {len(nets)} nets, single-pin nets: {bad or 'none'}")
sys.exit(1 if bad else 0)
