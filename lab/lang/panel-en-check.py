#!/usr/bin/env python3
"""Every Russian text of the panel (markup, placeholders, titles, t("…")) has English in EN:
otherwise the English panel and every language pack show it in Russian."""
import re, sys, json, html
src = open('crates/pf-registry/src/panel.html', encoding='utf-8').read()
i = src.index('const EN = {'); j = src.index('\n};', i)
en_block = src[i:j]
keys = set()
for m in re.finditer(r'"((?:[^"\\]|\\.)*)"\s*:\s*"', en_block):
    keys.add(json.loads('"' + m.group(1) + '"'))
cyr = re.compile(r'[А-Яа-яЁё]')
missing = {}
# static markup: text between tags outside <script>
markup = re.sub(r'<script.*?</script>', '', src, flags=re.S)
markup = re.sub(r'<style.*?</style>', '', markup, flags=re.S)
for m in re.finditer(r'>([^<>]+)<', markup):
    t = html.unescape(m.group(1)).strip()
    if t and cyr.search(t) and t not in keys:
        missing[t] = 'markup'
for m in re.finditer(r'(?:placeholder|title)="([^"]+)"', markup):
    t = html.unescape(m.group(1)).strip()
    if cyr.search(t) and t not in keys:
        missing[t] = 'attr'
# t("...") calls in script
for m in re.finditer(r'\bt\(\s*"((?:[^"\\]|\\.)*)"', src):
    try: t = json.loads('"' + m.group(1) + '"')
    except Exception: continue
    if cyr.search(t) and t not in keys:
        missing[t] = 't()'
# Texts handed to helpers that pass them through t(): sw(…), osw(…), st(…) rows of Options.
for m in re.finditer(r'\$\{\s*(?:sw|osw|st)\(([^\n]*)', src):
    for lit in re.finditer(r'"((?:[^"\\]|\\.)*)"', m.group(1)):
        try: t = json.loads('"' + lit.group(1) + '"')
        except Exception: continue
        if cyr.search(t) and t not in keys:
            missing[t] = 'option'
ALLOW = {"Русский", "РАЗРЕШАЮ OT"}
for k in ALLOW: missing.pop(k, None)
if missing:
    print("panel texts without English (add them to EN in panel.html):")
    for k in missing: print("  " + k[:120])
    sys.exit(1)
print("every panel text has English")
sys.exit(0)
