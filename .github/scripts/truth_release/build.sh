#!/usr/bin/env bash
# Run in the content repository at the commit selected by the workflow.
set -euo pipefail
assets=${1:?release asset directory required}
scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tool_root="$(git -C "$scripts" rev-parse --show-toplevel)"
producer="$(git -C "$tool_root" rev-parse HEAD)"
temp="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/truth-release.XXXXXXXX")"
trap 'rm -rf "$temp"' EXIT

project=tools/StrataLint.Cli/StrataLint.Cli.csproj
(cd "$tool_root" && dotnet restore "$project" --locked-mode &&
  dotnet build "$project" --no-restore --configuration Release)
issuer="$tool_root/tools/StrataLint.Cli/bin/Release/net10.0/StrataLint.dll"

rustup run 1.95.0 rustc --edition=2021 "$tool_root/tools/truth-build/src/main.rs" -o "$temp/truth-build"
"$temp/truth-build" "$scripts" "$temp" "$assets" "$issuer" "$producer"
