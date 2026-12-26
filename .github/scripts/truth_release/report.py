"""Assemble the release reader's canonical report from published rows and changed module ZIPs."""

import json
import os
from pathlib import Path
import subprocess
import sys
import zipfile


def write_changed_row(artifact, name, output, materials, publication):
    # The issuer reads statement identities from the raw row. The source-pinned
    # Inspector owns the module ZIP format, its provenance and canonical encoding.
    with zipfile.ZipFile(artifact) as bundle:
        members = publication.bundle_members(bundle, ('', '.materials.zip', '.provenance.json'))
        def read(suffix):
            with publication.open_zip_member(bundle, members[publication.RAW + suffix]) as stream:
                return publication.read_json(stream.read())
        module = materials.require_keys(read(''), {'schema', 'modules'}, 'native module report')
        if module['schema'] != materials.REPORT_SCHEMA or len(module['modules']) != 1:
            raise ValueError(f"invalid native module report for {name}")
        row, = module['modules']
        publication.require_module_keys(row)
        if row['module'] != name:
            raise ValueError(f"native module report does not match {name}")
        publication.check_origin(read('.provenance.json'), row, check_report=False)
        output.write(materials.canonical_json(row)[:-1])


def selected_modules(inventory):
    def unique_object(pairs):
        result = dict(pairs)
        if len(result) != len(pairs):
            raise ValueError("duplicate module in the report inventory")
        return result

    modules = json.loads(Path(inventory).read_bytes(), object_pairs_hook=unique_object)
    if not isinstance(modules, dict):
        raise ValueError("expected a module/source map from validate-inputs")
    for name, path in modules.items():
        if (not isinstance(path, str) or not path.endswith(".lean")
                or "\\" in path or any(part in ("", ".", "..") for part in path.split("/"))
                or not all(name.split(".")) or name != path[:-5].replace("/", ".")):
            raise ValueError(f"invalid module/source binding in the report inventory: {name!r}")
    return modules


def assemble_native(program, destination, previous, modules, wanted, artifacts, materials, publication):
    args = [program, 'assemble-publication-report', destination, previous]
    with subprocess.Popen(args, stdin=subprocess.PIPE) as child:
        with child.stdin as stream:
            stream.write(json.dumps(dict(modules=modules, reuse=sorted(wanted))).encode() + b'\n')
            for name in modules:
                if name not in wanted:
                    write_changed_row(artifacts / (name + ".zip"), name, stream, materials, publication)
                    stream.write(b'\n')
        if child.wait() != 0:
            raise ValueError("native Truth report assembly failed")
    print(f"Prepared {len(modules)} modules ({len(wanted)} reused) in {destination.stat().st_size} bytes", flush=True)


def assemble(root, destination):
    sys.path.insert(0, os.environ["TRUTH_RELEASE_INSPECTOR"])
    import materials
    import native
    import publication

    modules = sorted(selected_modules(os.environ["TRUTH_RELEASE_REPORT_MODULES"]))
    if not modules:
        raise ValueError("the configured report has no modules")
    artifacts = native.state(root) / "modules"
    base = Path(os.environ["TRUTH_RELEASE_BASE"])
    wanted = set()
    if (reuse_file := base / 'reuse.json').is_file():
        names = json.loads(reuse_file.read_bytes())
        if not isinstance(names, list) or not all(isinstance(n, str) for n in names):
            raise ValueError("expected a list of module names in reuse.json")
        wanted = set(names)
        if len(wanted) != len(names) or not wanted.issubset(modules):
            raise ValueError("unexpected reused module")
    assemble_native(os.environ["TRUTH_RELEASE_NATIVE_ASSEMBLER"], destination,
                    base / "raw-lean-report.json", modules, wanted, artifacts, materials, publication)


if __name__ == "__main__":
    assemble(Path.cwd(), Path(sys.argv[1]))
