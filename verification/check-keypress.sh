#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
if [[ $# -eq 0 ]]; then
  c++ -std=c++17 -O2 -Iverification/host -Iupstream/shaders verification/keypress.cpp -o "$dir/reference"
  "$dir/reference" > "$dir/reference.tsv"
  reference="$dir/reference.tsv"
else
  reference=$(realpath "$1")
fi
MT_KEYPRESS_REFERENCE="$reference" cargo test --locked --bin omaterm compare_original_keypress -- --ignored --nocapture
