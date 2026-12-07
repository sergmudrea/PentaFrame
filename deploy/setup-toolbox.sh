#!/bin/sh
# Tools the brain uses for documents, OCR, sound and video, installed up front
# (otherwise it installs each one when a task needs it). Debian/Ubuntu.
#   sudo sh deploy/setup-toolbox.sh            # everything (~1.5 GB with LibreOffice)
#   sudo LIGHT=1 sh deploy/setup-toolbox.sh    # without LibreOffice
#   MCP=0 skips Node.js and uv (needed for MCP servers started with npx / uvx)
set -eu
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)"; exit 1; }
PKGS="tesseract-ocr tesseract-ocr-eng tesseract-ocr-rus ocrmypdf poppler-utils qpdf python3-pypdf
pandoc python3-docx python3-openpyxl python3-pptx imagemagick ffmpeg sox yt-dlp unzip p7zip-full jq w3m lynx"
[ "${LIGHT:-0}" = 1 ] || PKGS="$PKGS libreoffice-nogui fonts-dejavu fonts-liberation"
apt-get update -qq
for p in $PKGS; do
  apt-get install -y -qq --no-install-recommends "$p" >/dev/null 2>&1 && echo "  ok  $p" || echo "  --  $p (not in this release; skipped)"
done
# Runtimes for MCP tool servers (npx ... / uvx ...): Node.js and uv.
if [ "${MCP:-1}" = 1 ]; then
  apt-get install -y -qq --no-install-recommends nodejs npm >/dev/null 2>&1 && echo "  ok  nodejs npm (npx)" || echo "  --  nodejs"
  if ! command -v uvx >/dev/null; then
    curl -LsSf https://astral.sh/uv/install.sh | env UV_INSTALL_DIR=/usr/local/bin INSTALLER_NO_MODIFY_PATH=1 sh >/dev/null 2>&1 && echo "  ok  uv (uvx)" || echo "  --  uv"
  fi
fi
echo "toolbox ready"
