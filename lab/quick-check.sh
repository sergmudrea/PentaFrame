#!/bin/sh
# The fast check before a push (about a minute): formatting, lint, unit tests, the panel's
# scripts, the language lists. CI runs the slow parts (e2e, images, plugins) only for what changed.
set -eu
cargo fmt --all --check
cargo clippy -q --workspace -- -D warnings
cargo test -q --workspace
sh lab/check-js.sh
python3 lab/lang/extract.py --check
cargo run -q -p pf-registry -- --lang-template | diff -q - lang/TEMPLATE.json >/dev/null || { echo "lang/TEMPLATE.json is out of date: cargo run -p pf-registry -- --lang-template > lang/TEMPLATE.json"; exit 1; }
echo "quick check: ok"
