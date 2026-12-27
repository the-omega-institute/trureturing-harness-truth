"""Publish the issued Truth archive under its content address."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess


PUBLICATION = "truth-release-publication.v1.json"
REPO = "the-omega-institute/trureturing"
REGISTRY = f"ghcr.io/{REPO}/truth-release"
ARTIFACT_TYPE = "application/vnd.theomega.truth-release.bundle.v1"


def release_files(directory):
    record = json.loads((directory / PUBLICATION).read_bytes())
    digest = record["release_digest"]
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
        raise ValueError("Invalid truth release digest")
    return digest, record["source_commit"], f"truth-release-{digest[7:]}.tar.gz"


def lookup(args, missing):
    result = subprocess.run(args, capture_output=True, text=True)
    if result.returncode and re.search(missing, result.stderr, re.I):
        return None
    if result.returncode:
        raise RuntimeError(result.stderr.strip())
    return json.loads(result.stdout)


def oci(assets):
    digest, commit, archive = release_files(assets)
    tag = f"{REGISTRY}:release-{digest[7:]}"
    describe = ["oras", "manifest", "fetch", "--descriptor", tag]
    descriptor = lookup(describe, r"MANIFEST_UNKNOWN|manifest unknown|: not found\s*$")
    if descriptor is None:
        subprocess.run(["oras", "push", tag, "--artifact-type", ARTIFACT_TYPE,
                        "--annotation", f"org.opencontainers.image.source=https://github.com/{REPO}/commit/{commit}",
                        "--annotation", f"org.opencontainers.image.revision={commit}",
                        "--annotation", f"org.theomega.truth-release.release-digest={digest}",
                        f"{archive}:{ARTIFACT_TYPE}+tar+gzip"], cwd=assets, check=True)
        descriptor = json.loads(subprocess.check_output(describe))
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        print("digest=" + descriptor["digest"], file=output)
        print(f"reference={REGISTRY}@" + descriptor["digest"], file=output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["oci"])
    parser.add_argument("assets", type=Path)
    oci(parser.parse_args().assets)


if __name__ == "__main__":
    main()
