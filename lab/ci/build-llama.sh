#!/usr/bin/env bash
# The llama.cpp build the farms hand to their computers (PentaFrame Engines):
#   llama-server-avx2  processors with AVX2/FMA/F16C (most since 2013-2015)
#   llama-server       any x86-64
#   rpc-server(-avx2)  shard mode: a part of a model on a computer, driven by the head
# both static (any Linux, old Debian included), plus VERSION and llama.cpp's LICENSE (MIT).
# Usage: build-llama.sh OUT_DIR [REF]   (REF: a llama.cpp tag like b8064; default: the newest)
set -euo pipefail
OUT=$1
REF=${2:-$(cat "$(dirname "$0")/llama.cpp.ref" 2>/dev/null || echo latest)}
URL=https://github.com/ggml-org/llama.cpp
if [ "$REF" = latest ]; then
  REF=$(git ls-remote --tags --refs "$URL" | awk -F/ '{print $3}' | grep -E '^b[0-9]+$' | sort -V | tail -1)
fi
echo "llama.cpp $REF"
S=$(mktemp -d)
git clone -q --depth 1 --branch "$REF" "$URL" "$S/src"
COMMIT=$(git -C "$S/src" rev-parse --short HEAD)
common=(-DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DLLAMA_CURL=OFF -DLLAMA_OPENSSL=OFF -DGGML_OPENMP=OFF -DGGML_NATIVE=OFF
  -DGGML_BACKEND_DL=OFF -DGGML_RPC=ON -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_BUILD_SERVER=ON
  -DCMAKE_EXE_LINKER_FLAGS=-static)
cmake -S "$S/src" -B "$S/any" "${common[@]}" -DGGML_AVX=OFF -DGGML_AVX2=OFF -DGGML_FMA=OFF -DGGML_F16C=OFF >/dev/null
cmake --build "$S/any" --target llama-server ggml-rpc-server -j "$(nproc)" >/dev/null
cmake -S "$S/src" -B "$S/avx2" "${common[@]}" -DGGML_AVX=ON -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON >/dev/null
cmake --build "$S/avx2" --target llama-server ggml-rpc-server -j "$(nproc)" >/dev/null
P=$S/pkg; mkdir -p "$P"
install -m 755 "$S/any/bin/llama-server" "$P/llama-server"
install -m 755 "$S/avx2/bin/llama-server" "$P/llama-server-avx2"
# Shard mode (stage 3): a part of a model on this computer, driven by the group's head.
install -m 755 "$S/any/bin/ggml-rpc-server" "$P/rpc-server"
install -m 755 "$S/avx2/bin/ggml-rpc-server" "$P/rpc-server-avx2"
strip "$P"/llama-server* "$P"/rpc-server* || true
cp "$S/src/LICENSE" "$P/LICENSE"
echo "$REF ($COMMIT)" > "$P/VERSION"
file "$P/llama-server" | grep -q 'statically linked' || { echo "llama-server is not static"; file "$P/llama-server"; exit 1; }
"$P/llama-server" --version 2>&1 | head -3
mkdir -p "$OUT"
tar -czf "$OUT/llama.cpp-linux-x86_64.tar.gz" -C "$P" .
ls -la "$OUT/llama.cpp-linux-x86_64.tar.gz"
