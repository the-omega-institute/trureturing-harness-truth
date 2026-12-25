#!/bin/sh
# Bind the generated pack to the release and prepare the three local assets.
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
if [ -n "${TRUTH_RELEASE_NATIVE_EXPORTER:-}" ]; then
  set -- "$@" --native-exporter "$TRUTH_RELEASE_NATIVE_EXPORTER"
fi
if [ -n "${TRUTH_RELEASE_NATIVE_BUNDLER:-}" ]; then
  set -- "$@" --native-bundler "$TRUTH_RELEASE_NATIVE_BUNDLER"
fi
if [ -n "${TRUTH_RELEASE_NATIVE_SNAPSHOT:-}" ]; then
  set -- "$@" --native-snapshot "$TRUTH_RELEASE_NATIVE_SNAPSHOT"
fi
if [ -n "${TRUTH_RELEASE_NATIVE_REUSE:-}" ]; then
  set -- "$@" --native-reuse "$TRUTH_RELEASE_NATIVE_REUSE"
fi
if [ -n "${TRUTH_RELEASE_NATIVE_GRAPH:-}" ]; then
  set -- "$@" --native-graph "$TRUTH_RELEASE_NATIVE_GRAPH"
fi
if [ -n "${TRUTH_RELEASE_NATIVE_TOPOLOGY:-}" ]; then
  set -- "$@" --native-topology "$TRUTH_RELEASE_NATIVE_TOPOLOGY"
fi
if [ -n "${TRUTH_RELEASE_NATIVE_DOCUMENTS:-}" ]; then
  set -- "$@" --native-documents "$TRUTH_RELEASE_NATIVE_DOCUMENTS"
fi
if [ -n "${TRUTH_RELEASE_NATIVE_CLOSURE:-}" ]; then
  set -- "$@" --native-closure "$TRUTH_RELEASE_NATIVE_CLOSURE"
fi
mkdir -p "$assets"
dotnet "$issuer" truth-release --candidate-lean-report "$temp/raw-lean-report.json" --out "$temp/bundle" \
  --dag-output "$assets/DAG.md" --scribe-pack "$pack" --scribe-pack-digest "$digest" \
  --producer-package-commit "$producer" --produced-at "$produced" \
  --commit-on-protected-dev true "$@"
python3 "$scripts/publish.py" prepare "$temp/bundle" "$assets"
