#!/bin/sh
# Bind the generated pack to the release and prepare the bundle and publication record.
set -eu
scripts=$1
temp=$2
assets=$3
issuer=$4
producer=$5
"$issuer" "$temp" "$producer"
mkdir -p "$assets"
python3 "$scripts/publish.py" prepare "$temp/bundle" "$assets"
