#!/bin/sh
# Bind the generated pack to the release and prepare the bundle and publication record.
set -eu
scripts=$1
temp=$2
assets=$3
issuer=$4
producer=$5
pack=Generated/scribe-release/scribe-resources.zip
unzip -p "$pack" manifest.json > "$temp/manifest.json"
digest=$(jq -er .totalSha256 "$temp/manifest.json")
produced=$(git show -s --format=%cI HEAD)

set --
if [ -n "${TRUTH_RELEASE_BASE:-}" ] && [ -f "$TRUTH_RELEASE_BASE/reuse.json" ]; then
  set -- --base-release "$TRUTH_RELEASE_BASE"
fi
set -- "$@" --native-exporter "${TRUTH_RELEASE_NATIVE_EXPORTER:?missing Rust exporter}" \
  --native-closure "${TRUTH_RELEASE_NATIVE_CLOSURE:?missing Lean closure reader}"
mkdir -p "$assets"
dotnet "$issuer" truth-release --candidate-lean-report "$temp/raw-lean-report.json" --out "$temp/bundle" \
  --scribe-pack "$pack" --scribe-pack-digest "$digest" \
  --producer-package-commit "$producer" --produced-at "$produced" \
  --commit-on-protected-dev true "$@"
python3 "$scripts/publish.py" prepare "$temp/bundle" "$assets"
