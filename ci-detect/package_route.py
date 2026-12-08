#!/usr/bin/env python3
"""Package the native Admission route and record the source and archive identity."""
import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import tarfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("license", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("platform", choices=("linux-x86_64", "linux-aarch64", "macos-aarch64"))
parser.add_argument("source_sha")
parser.add_argument("source_tree")
args = parser.parse_args()
if not all(re.fullmatch(r"[0-9a-f]{40}", oid) for oid in (args.source_sha, args.source_tree)):
    parser.error("source_sha and source_tree must be full Git object IDs")
if not args.binary.stat().st_mode & 0o111:
    parser.error("binary must be executable")

args.output.mkdir(parents=True, exist_ok=True)
stem = f"trureturing-admission-route-{args.platform}"
asset = args.output / f"{stem}.tar.gz"
executable = args.binary.read_bytes()
with asset.open("xb") as raw:
    with gzip.GzipFile(fileobj=raw, filename="", mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w", format=tarfile.USTAR_FORMAT) as archive:
            for name, mode, data in (
                ("trureturing-admission", 0o755, executable),
                ("LICENSE", 0o644, args.license.read_bytes()),
            ):
                member = tarfile.TarInfo(name)
                member.mode = mode
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))

with asset.open("rb") as raw:
    asset_sha = hashlib.file_digest(raw, "sha256").hexdigest()
result = {
    "source_sha": args.source_sha,
    "source_tree": args.source_tree,
    "platform": args.platform,
    "asset": asset.name,
    "sha256": asset_sha,
    "executable_sha256": hashlib.sha256(executable).hexdigest(),
}
with (args.output / f"{stem}.json").open("x", encoding="utf-8") as output:
    json.dump(result, output, indent=2)
    output.write("\n")
