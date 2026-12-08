#!/bin/sh
# The panel's and the family page's scripts must at least parse: one syntax error leaves a blank page.
set -eu
for f in crates/pf-registry/src/panel.html crates/pf-registry/src/me.html crates/pf-registry/src/m.html; do
  python3 -c "import re,sys;s=open(sys.argv[1]).read();print('\n;\n'.join(re.findall(r'<script[^>]*>(.*?)</script>',s,re.S)))" "$f" > /tmp/pf-check.js
  node --check /tmp/pf-check.js || { echo "JavaScript syntax error in $f"; exit 1; }
done
echo "panel scripts parse"
