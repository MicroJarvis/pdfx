#!/bin/sh
# Explicit setup only. Runtime never downloads a library or searches PATH.
set -eu
test "$(uname -sm)" = "Darwin arm64"
base="$HOME/Library/Caches/com.microjarvis.pdfx"
mkdir -p "$base"
tmp=$(mktemp -d "$base/install.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
archive=${1:-"$tmp/pdfium.tgz"}
if [ "$#" -eq 0 ]; then
  curl -fL --retry 3 https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-mac-arm64.tgz -o "$archive"
fi
echo "44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46  $archive" | shasum -a 256 -c -
mkdir "$tmp/dist"
tar -xzf "$archive" -C "$tmp/dist"
echo "fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8  $tmp/dist/lib/libpdfium.dylib" | shasum -a 256 -c -
dest="$base/pdfium-8179-mac-arm64"
if [ ! -e "$dest" ]; then mv "$tmp/dist" "$dest"; fi
echo "fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8  $dest/lib/libpdfium.dylib" | shasum -a 256 -c -
