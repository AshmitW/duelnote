#!/bin/sh
# Builds the damage calculator into one script for Duelnote's embedded
# JavaScript engine. Needs Node.js and esbuild (installed with the
# calculator's own dependencies or globally).
# Usage: build.sh <damage-calc checkout> <output .js>
set -eu
src=$(cd "$1" && pwd)
out=$2
here=$(cd "$(dirname "$0")" && pwd)
cp "$here/entry.ts" "$src/duelnote-entry.ts"
trap 'rm -f "$src/duelnote-entry.ts"' EXIT
cd "$src"
esbuild duelnote-entry.ts --bundle --format=iife --target=es2020 \
  --minify --legal-comments=none --outfile="$out"
