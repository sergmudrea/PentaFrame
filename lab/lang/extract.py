#!/usr/bin/env python3
"""Collects every Russian/English text pair the farm's programs say (the Telegram bot, the
console, messages) into crates/pf-registry/lang/server.json. Language packs translate these.

  python3 lab/lang/extract.py          write the file
  python3 lab/lang/extract.py --check  fail if the file is out of date (CI)

Pairs found: `if ru { "…" } else { "…" }` (also with format!), say("…", "…"),
("cmd", "…", "…") menu rows and ("…", "…") tables. Placeholders ({}, {name}, {x:02}) become {1}, {2}… in order.
"""
import json, os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SRC = os.path.join(ROOT, "crates", "pf-registry", "src")
OUT = os.path.join(ROOT, "crates", "pf-registry", "lang", "server.json")

LIT = re.compile(r'"((?:[^"\\]|\\.)*)"', re.S)  # "\\." covers an escaped line end too (no second branch: it backtracks forever)


def unescape(s, fmt):
    s = re.sub(r"\\\n\s*", "", s)
    out, i = [], 0
    while i < len(s):
        c = s[i]
        if c == "\\" and i + 1 < len(s):
            n = s[i + 1]
            out.append({"n": "\n", "t": "\t", '"': '"', "\\": "\\", "'": "'", "r": "", "0": ""}.get(n, n))
            i += 2
            continue
        out.append(c)
        i += 1
    s = "".join(out)
    if fmt:
        k = [0]

        def ph(m):
            k[0] += 1
            return "{%d}" % k[0]

        s = s.replace("{{", "\x00").replace("}}", "\x01")
        s = re.sub(r"\{[^{}]*\}", ph, s)
        s = s.replace("\x00", "{").replace("\x01", "}")
    return s


def lit_at(text, pos, span=60):
    """The string literal starting within `span` chars after pos (skipping format!( etc.)."""
    m = LIT.search(text, pos, pos + span + 20000)
    if not m or m.start() - pos > span:
        return None
    between = text[pos:m.start()]
    if not re.fullmatch(r"[\s(]*(?:format!\s*\(\s*)?", between):
        return None
    return unescape(m.group(1), "format!" in between), m.end()


def pairs(text):
    found = []
    for m in re.finditer(r"\bif (?:ru|ui_ru) \{", text):
        a = lit_at(text, m.end())
        if not a:
            continue
        e = re.compile(r"\}\s*else\s*\{").search(text, a[1], a[1] + 3000)
        if not e:
            continue
        b = lit_at(text, e.end())
        if b:
            found.append((a[0], b[0]))
    for m in re.finditer(r"\bsay\(\s*", text):
        a = lit_at(text, m.end(), 5)
        if not a:
            continue
        c = re.compile(r"\s*,\s*").match(text, a[1])
        if not c:
            continue
        b = lit_at(text, c.end(), 5)
        if b:
            found.append((a[0], b[0]))
    for m in re.finditer(r'\(\s*"[a-z]+",\s*', text):
        a = lit_at(text, m.end(), 2)
        if not a:
            continue
        c = re.compile(r"\s*,\s*").match(text, a[1])
        b = c and lit_at(text, c.end(), 2)
        if b and re.search(r"[А-Яа-яЁё]", a[0]) and not re.search(r"[А-Яа-яЁё]", b[0]):
            found.append((a[0], b[0]))
    # ("key", "Имя", "Name", "Описание", "About") rows: the modules table, two pairs per row.
    for m in re.finditer(r'\(\s*"[a-z]+",\s*', text):
        lits, pos = [], m.end()
        for _ in range(4):
            a = lit_at(text, pos, 2)
            if not a:
                break
            lits.append(a[0])
            c = re.compile(r"\s*,?\s*").match(text, a[1])
            pos = c.end() if c else a[1]
        if len(lits) == 4 and re.match(r"\s*\)", text[pos:pos + 3]):
            for ru, en in ((lits[0], lits[1]), (lits[2], lits[3])):
                if re.search(r"[А-Яа-яЁё]", ru) and not re.search(r"[А-Яа-яЁё]", en):
                    found.append((ru, en))
    # "core_ru": "…", "core_en": "…" in JSON answers.
    for m in re.finditer(r'"(\w+)_ru":\s*', text):
        a = lit_at(text, m.end(), 1)
        if not a:
            continue
        e = re.compile(r'\s*,\s*"' + m.group(1) + r'_en":\s*').match(text, a[1])
        b = e and lit_at(text, e.end(), 1)
        if b:
            found.append((a[0], b[0]))
    # ("русский", "English") pairs: tables of words and reasons.
    for m in re.finditer(r'\(\s*(?=")', text):
        a = lit_at(text, m.end(), 1)
        if not a:
            continue
        c = re.compile(r"\s*,\s*").match(text, a[1])
        b = c and lit_at(text, c.end(), 1)
        if b and re.match(r"\s*\)", text[b[1]:b[1] + 3]) and re.search(r"[А-Яа-яЁё]", a[0]) and not re.search(r"[А-Яа-яЁё]", b[0]):
            found.append((a[0], b[0]))
    return found


def english_only(text):
    """Errors and notes the farm says only in English: err(StatusCode::…, "…"), Err("…".into())."""
    out = []
    for m in re.finditer(r'\b(?:err\(\s*StatusCode::[A-Z_]+,\s*|AppError\(\s*StatusCode::[A-Z_]+,\s*|Err\(\s*)', text):
        a = lit_at(text, m.end(), 12)
        if a and re.search(r"[A-Za-z]{3}", a[0]) and " " in a[0]:
            out.append(a[0])
    return out


def collect():
    entries, seen = [], set()
    for name in sorted(os.listdir(SRC)):
        if not name.endswith(".rs"):
            continue
        text = open(os.path.join(SRC, name), encoding="utf-8").read()
        for ru, en in pairs(text):
            if not re.search(r"[А-Яа-яЁё]", ru) or not en.strip():
                continue
            rl, el = ru.split("\n"), en.split("\n")
            if len(rl) != len(el):
                rl, el = [ru], [en]
            for r, e in zip(rl, el):
                e2, r2 = e.strip(), r.strip()
                if not e2 or not re.search(r"[A-Za-z]", e2) or e2 in seen:
                    continue
                seen.add(e2)
                entries.append({"en": e2, "ru": r2, "where": name})
        for en in english_only(text):
            e2 = en.strip()
            if e2 and e2 not in seen and not re.search(r"[А-Яа-яЁё]", e2):
                seen.add(e2)
                entries.append({"en": e2, "ru": "", "where": name})
    return entries


def main():
    data = json.dumps(collect(), ensure_ascii=False, indent=1) + "\n"
    if "--check" in sys.argv:
        old = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else ""
        if old != data:
            sys.exit("crates/pf-registry/lang/server.json is out of date: run python3 lab/lang/extract.py")
        return
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    open(OUT, "w", encoding="utf-8").write(data)
    print(f"{OUT}: {data.count(chr(10)+' {')} strings")


main()
