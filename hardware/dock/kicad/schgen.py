#!/usr/bin/env python3
"""Writes KiCad 7 schematics from a short Python description of the parts and their nets.

Every pin gets a net label (or a no-connect flag), so the schematic is complete and checkable
(ERC, netlist) without hand-drawn wires; symbols come from KiCad's own libraries.

    part("U1", "Regulator_Switching:TPS54560BDDA", "TPS54560B", {"VIN": "+48V_SW", ...})

Pins are named by their name or number ("#5"). Pins left out are flagged as not connected,
and listed on the console so nothing is forgotten by accident.
"""
import os
import re
import uuid

LIBDIR = os.environ.get("KICAD7_SYMBOL_DIR", "/usr/share/kicad/symbols")


def parse(s):
    tok = re.compile(r'\(|\)|"(?:[^"\\]|\\.)*"|[^\s()]+')
    st = [[]]
    for m in tok.finditer(s):
        t = m.group(0)
        if t == "(":
            st.append([])
        elif t == ")":
            x = st.pop()
            st[-1].append(x)
        else:
            st[-1].append(t)
    return st[0]


def dump(e, ind=0):
    """Back to text, keeping the order of atoms and lists."""
    if not isinstance(e, list):
        return e
    if all(not isinstance(x, list) for x in e):
        return "(" + " ".join(e) + ")"
    out = "("
    first = True
    for x in e:
        if isinstance(x, list):
            out += "\n" + "  " * (ind + 1) + dump(x, ind + 1)
        else:
            out += ("" if first else " ") + x
        first = False
    return out + ")"


_libs = {}


def lib(name):
    if name not in _libs:
        _libs[name] = parse(open(os.path.join(LIBDIR, name + ".kicad_sym"), encoding="utf-8").read())[0]
    return _libs[name]


def q(s):
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def symbol_def(lib_id):
    """The symbol, flattened (derived symbols copied from their parent), named Lib:Name."""
    libname, name = lib_id.split(":")
    tree = lib(libname)
    byname = {e[1].strip('"'): e for e in tree if isinstance(e, list) and e and e[0] == "symbol"}
    sym = byname[name]
    ext = [e for e in sym if isinstance(e, list) and e[0] == "extends"]
    if ext:
        parent = byname[ext[0][1].strip('"')]
        pname = parent[1].strip('"')
        props = {e[1]: e for e in sym if isinstance(e, list) and e[0] == "property"}
        body = []
        for e in parent[2:]:
            if isinstance(e, list) and e[0] == "property" and e[1] in props:
                body.append(props[e[1]])
            elif isinstance(e, list) and e[0] == "symbol":
                c = [x for x in e]
                c[1] = q(c[1].strip('"').replace(pname, name, 1))
                body.append(c)
            else:
                body.append(e)
        for k, v in props.items():
            if not any(isinstance(b, list) and b[0] == "property" and b[1] == k for b in body):
                body.append(v)
        sym = ["symbol", q(name)] + body
    sym = [x for x in sym]
    sym[1] = q(lib_id)
    return sym


def pins_of(sym):
    out = []
    for sub in sym:
        if isinstance(sub, list) and sub[0] == "symbol":
            parts = sub[1].strip('"').rsplit("_", 2)
            unit = int(parts[-2])
            for p in sub:
                if isinstance(p, list) and p[0] == "pin":
                    at = [x for x in p if isinstance(x, list) and x[0] == "at"][0]
                    nm = [x for x in p if isinstance(x, list) and x[0] == "name"][0][1].strip('"')
                    nu = [x for x in p if isinstance(x, list) and x[0] == "number"][0][1].strip('"')
                    out.append(
                        dict(unit=unit, type=p[1], name=nm, num=nu, x=float(at[1]), y=float(at[2]), rot=float(at[3]) if len(at) > 3 else 0.0, hide="hide" in p)
                    )
    return out


def prop(sym, key):
    for e in sym:
        if isinstance(e, list) and e[0] == "property" and e[1] == q(key):
            return e[2].strip('"')
    return ""


class Sheet:
    def __init__(self, title, project, rev="0.1", comment=""):
        self.title, self.project, self.rev, self.comment = title, project, rev, comment
        self.parts, self.flags, self.notes = [], [], []
        self.auto_nc = []
        self.cur_block = ""
        self.blocks = []

    def block(self, title):
        """Starts a new group of parts on its own row, with a heading."""
        self.cur_block = title
        self.blocks.append(title)

    def part(self, ref, lib_id, value, nets, footprint=None, unit=1, note="", dnp=False):
        self.parts.append(dict(ref=ref, lib_id=lib_id, value=value, nets=nets, footprint=footprint, unit=unit, note=note, dnp=dnp, block=self.cur_block))

    def flag(self, *nets):
        """PWR_FLAG on nets that are fed from a connector or a passive part."""
        self.flags.extend(nets)

    def text(self, s):
        self.notes.append(s)

    def write(self, path, cols=6):
        root = str(uuid.uuid4())
        lib_syms, placed, out_items = {}, [], []
        x0, y0, cw, rowh = 25.0, 25.0, 0.0, 0.0
        x, y = x0, y0
        col = 0
        items = list(self.parts)
        for i, n in enumerate(self.flags):
            items.append(dict(ref=f"#FLG{i + 1:02d}", lib_id="power:PWR_FLAG", value="PWR_FLAG", nets={"#1": n}, footprint="", unit=1, note="", dnp=False, block="Power flags"))
        # Multi-unit symbols (a big chip drawn in parts): every unit is placed.
        expanded = []
        for it in items:
            sym = lib_syms.setdefault(it["lib_id"], symbol_def(it["lib_id"]))
            units = sorted({p["unit"] for p in pins_of(sym) if p["unit"] > 0}) or [1]
            if len(units) > 1:
                shared = dict(used=set())
                for k, u in enumerate(units):
                    expanded.append(dict(it, unit=u, _shared=shared, _first=k == 0, _last=k == len(units) - 1))
            else:
                expanded.append(dict(it, _shared=dict(used=set()), _first=True, _last=True))
        items = expanded
        sizes = {"A3": (420, 297), "A2": (594, 420), "A1": (841, 594), "A0": (1189, 841)}

        def block_layout(its, width):
            """Parts of one block, rows within `width`; positions relative to the block's corner."""
            out, x, y, rowh, maxw = [], 0.0, 10.0, 0.0, 0.0
            for it in its:
                sym = lib_syms[it["lib_id"]]
                pins = [p for p in pins_of(sym) if p["unit"] == it["unit"] or (p["unit"] == 0 and it["_first"])]
                xs = [p["x"] for p in pins] or [0]
                ys = [p["y"] for p in pins] or [0]
                nets = it["nets"]

                def room(rot):
                    names = [nets.get(p["name"]) or nets.get("#" + p["num"]) or "" for p in pins if int(p["rot"]) == rot]
                    return max([len(n) for n in names] + [0]) * 1.15 + 3

                left, right, top, bot = room(0), room(180), room(270), room(90)
                w = (max(xs) - min(xs)) + left + right + 10
                h = (max(ys) - min(ys)) + top + bot + 10
                if x + w > width and x > 0:
                    x, y, rowh = 0.0, y + rowh, 0.0
                out.append((it, sym, pins, x - min(xs) + left + 5, y + max(ys) + top + 8))
                x += w
                maxw = max(maxw, x)
                rowh = max(rowh, h)
            return out, maxw, y + rowh

        groups = []
        for it in items:
            if not groups or groups[-1][0] != it.get("block"):
                groups.append((it.get("block"), []))
            groups[-1][1].append(it)

        def layout(width):
            placed, heads = [], []
            bw = max(150.0, (width - 2 * x0) / 2 - 10)
            x, y, rowh = x0, y0, 0.0
            for title, its in groups:
                parts, w, h = block_layout(its, bw)
                w = max(w, len(title or "") * 2.1)
                if x + w > width - 20 and x > x0:
                    x, y, rowh = x0, y + rowh + 6, 0.0
                heads.append((title, x, y))
                for it, sym, pins, px, py in parts:
                    placed.append((it, sym, pins, round((x + px) / 2.54) * 2.54, round((y + py) / 2.54) * 2.54))
                x += w + 15
                rowh = max(rowh, h)
            return placed, heads, y + rowh

        for paper, (pw, ph) in sizes.items():
            placed, heads, bottom = layout(pw)
            if os.environ.get("SCHGEN_DEBUG"):
                print(paper, round(bottom))
            if bottom + 8 + 4 * len(self.notes) + 18 < ph:
                break
        maxy = bottom + 10
        L = []
        L.append(f'(kicad_sch (version 20230121) (generator pentaframe_schgen)\n  (uuid {root})\n  (paper "{paper}")')
        L.append(
            f"  (title_block (title {q(self.title)}) (date \"2026-12-09\") (rev {q(self.rev)}) (company \"PENTAFRAME\") (comment 1 {q(self.comment)}) (comment 2 \"Generated by hardware/dock/kicad/schgen.py: every pin carries its net label\"))"
        )
        L.append("  (lib_symbols")
        for s in lib_syms.values():
            L.append("    " + dump(s, 2))
        L.append("  )")
        for it, sym, pins, sx, sy in placed:
            nets = dict(it["nets"])
            used = it["_shared"]["used"]

            def net_for(p):
                for key in (p["name"], "#" + p["num"]):
                    if key in nets:
                        used.add(key)
                        return nets[key]
                return None

            u = str(uuid.uuid4())
            fp = it["footprint"] if it["footprint"] is not None else prop(sym, "Footprint")
            is_power = it["lib_id"].startswith("power:")
            L.append(
                f'  (symbol (lib_id {q(it["lib_id"])}) (at {sx:.2f} {sy:.2f} 0) (unit {it["unit"]})\n    (in_bom {"no" if is_power else "yes"}) (on_board {"no" if is_power else "yes"}) (dnp {"yes" if it["dnp"] else "no"}) (fields_autoplaced)\n    (uuid {u})'
            )
            top = sy - max([p["y"] for p in pins] or [0]) - 3.81
            bot = sy - min([p["y"] for p in pins] or [0]) + 3.81
            L.append(f'    (property "Reference" {q(it["ref"])} (at {sx:.2f} {top:.2f} 0) (effects (font (size 1.27 1.27)){" hide" if is_power else ""}))')
            L.append(f'    (property "Value" {q(it["value"])} (at {sx:.2f} {bot:.2f} 0) (effects (font (size 1.27 1.27))))')
            L.append(f'    (property "Footprint" {q(fp)} (at {sx:.2f} {sy:.2f} 0) (effects (font (size 1.27 1.27)) hide))')
            L.append(f'    (property "Datasheet" {q(prop(sym, "Datasheet"))} (at {sx:.2f} {sy:.2f} 0) (effects (font (size 1.27 1.27)) hide))')
            if it["note"]:
                L.append(f'    (property "Note" {q(it["note"])} (at {sx:.2f} {bot + 2.54:.2f} 0) (effects (font (size 1.0 1.0)) hide))')
            for p in pins:
                L.append(f'    (pin {q(p["num"])} (uuid {uuid.uuid4()}))')
            L.append(f'    (instances (project {q(self.project)} (path "/{root}" (reference {q(it["ref"])}) (unit {it["unit"]}))))')
            L.append("  )")
            for p in pins:
                px, py = sx + p["x"], sy - p["y"]
                n = net_for(p)
                if p["hide"] and n is None:
                    continue
                if n is None:
                    if p["type"] != "no_connect":
                        out_items.append(f"  (no_connect (at {px:.2f} {py:.2f}) (uuid {uuid.uuid4()}))")
                        if not is_power:
                            self.auto_nc.append(f'{it["ref"]}.{p["num"]} {p["name"]}')
                    continue
                if n == "NC":
                    out_items.append(f"  (no_connect (at {px:.2f} {py:.2f}) (uuid {uuid.uuid4()}))")
                    continue
                ang = (int(p["rot"]) + 180) % 360
                just = {0: "left", 180: "right", 90: "left", 270: "right"}[ang]
                out_items.append(f'  (label {q(n)} (at {px:.2f} {py:.2f} {ang}) (fields_autoplaced) (effects (font (size 1.27 1.27)) (justify {just} bottom)) (uuid {uuid.uuid4()}))')
            missing = set(nets) - used
            if missing and it["_last"]:
                raise SystemExit(f'{it["ref"]} ({it["lib_id"]}): no pins named {sorted(missing)}; pins: {[(p["num"], p["name"]) for p in pins]}')
        for title, hx, hy in heads:
            if title:
                out_items.append(f'  (text {q(title)} (at {hx:.2f} {hy + 4:.2f} 0) (effects (font (size 2.5 2.5) bold) (justify left bottom)) (uuid {uuid.uuid4()}))')
        ty = maxy + 4
        for s in self.notes:
            out_items.append(f'  (text {q(s)} (at 40 {ty:.2f} 0) (effects (font (size 1.6 1.6)) (justify left bottom)) (uuid {uuid.uuid4()}))')
            ty += 4 + 2.6 * s.count("\n")
        L.extend(out_items)
        L.append(f'  (sheet_instances (path "/" (page "1")))\n)')
        with open(path, "w", encoding="utf-8") as f:
            f.write("\n".join(L) + "\n")
        return self

    def bom(self, path):
        rows = {}
        for it in self.parts:
            if it["lib_id"].startswith("power:"):
                continue
            sym = symbol_def(it["lib_id"])
            fp = it["footprint"] if it["footprint"] is not None else prop(sym, "Footprint")
            k = (it["value"], fp, it["note"], it["dnp"])
            rows.setdefault(k, []).append(it["ref"])

        def natural(r):
            m = re.match(r"([A-Za-z#]+)(\d+)", r)
            return (m.group(1), int(m.group(2))) if m else (r, 0)

        with open(path, "w", encoding="utf-8") as f:
            f.write("Qty,References,Value,Footprint,Note\n")
            for (v, fp, note, dnp), refs in sorted(rows.items(), key=lambda kv: natural(sorted(kv[1], key=natural)[0])):
                refs = sorted(refs, key=natural)
                f.write(f'{len(refs)},"{" ".join(refs)}","{v}","{fp}","{("DNP; " if dnp else "") + note}"\n')
