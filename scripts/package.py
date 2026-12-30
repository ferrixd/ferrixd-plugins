#!/usr/bin/env python3
"""Put the built plugins into a folder, ready to install or to release.

    package.py [--out dist]

Takes the modules that `cargo build --release --target wasm32-unknown-unknown`
made, names them as the catalog does, and writes the manifest of each and
SHA256SUMS. Everything in a manifest comes from catalog/*.toml.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

import catalog

BUILT = catalog.REPO / "target" / "wasm32-unknown-unknown" / "release"


def manifest(entry: dict, digest: str) -> str:
    fields = {
        "name": entry["module"], "version": entry["version"], "abi": entry["abi"],
        "description": entry["summary"], "capabilities": entry["capabilities"], "sha256": digest,
    }
    return "".join(f"{key} = {json.dumps(value, ensure_ascii=False)}\n" for key, value in fields.items())


def package(entries: list[dict], out: Path, built: Path = BUILT) -> list[Path]:
    """The files written, in the order of SHA256SUMS."""
    out.mkdir(parents=True, exist_ok=True)
    written = []
    for entry in sorted((e for e in entries if "module" in e), key=lambda e: e["module"]):
        # Cargo names a library with `_` where the crate has a `-`.
        module = (built / f"{catalog.crate_of(entry).replace('-', '_')}.wasm").read_bytes()
        for name, content in (
            (f"{entry['module']}.wasm", module),
            (f"{entry['module']}.plugin.toml", manifest(entry, hashlib.sha256(module).hexdigest()).encode()),
        ):
            (out / name).write_bytes(content)
            (out / name).chmod(0o644)  # whatever the umask: the server is another user
            written.append(out / name)
    sums = "".join(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n" for path in written)
    (out / "SHA256SUMS").write_text(sums)
    return [*written, out / "SHA256SUMS"]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, default=catalog.REPO / "dist", help="the folder (dist)")
    args = parser.parse_args()
    entries, problems = catalog.load()
    if problems:
        raise SystemExit("\n".join(problems))
    for path in package(entries, args.out):
        print(f"{path.stat().st_size:8}  {path}")


if __name__ == "__main__":
    main()
