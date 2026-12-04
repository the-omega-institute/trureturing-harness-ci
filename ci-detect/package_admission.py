"""Package the native admission command and its framework-dependent publish output."""
import argparse
import gzip
import io
import re
import tarfile
from pathlib import Path


def directory_admission_limit(source):
    matches = re.findall(r"^\s*internal const int DirectoryFileLimit = ([1-9][0-9]*);\s*$",
                         source.read_text(), re.MULTILINE)
    if len(matches) != 1:
        raise ValueError("expected one positive DirectoryFileLimit in the pinned enforcement source")
    return (matches[0] + "\n").encode("ascii")


def package(command, managed, runtime, output, structure_source=None):
    limit = directory_admission_limit(structure_source) if structure_source is not None else None
    files = {"trureturing-admission": command}
    for path in sorted(managed.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(managed)
        if relative.parts[0] == "runtimes" and relative.parts[1] != runtime:
            continue
        files["managed/" + relative.as_posix()] = path
    for name in ("StrataLint.dll", "StrataLint.deps.json", "StrataLint.runtimeconfig.json",
                 "StrataLint.Engine.dll", "StrataLint.Scribe.dll", "Microsoft.CodeAnalysis.CSharp.dll"):
        if "managed/" + name not in files:
            raise ValueError(f"missing published admission dependency: {name}")
    with output.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as archive:
            if limit is not None:
                member = tarfile.TarInfo("directory-admission-limit")
                member.size = len(limit)
                member.mode = 0o644
                archive.addfile(member, io.BytesIO(limit))
            for name, path in files.items():
                member = tarfile.TarInfo(name)
                member.size = path.stat().st_size
                member.mode = 0o755 if name == "trureturing-admission" else 0o644
                with path.open("rb") as contents:
                    archive.addfile(member, contents)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", type=Path)
    parser.add_argument("managed", type=Path)
    parser.add_argument("runtime", choices=("linux-x64", "linux-arm64", "osx-arm64"))
    parser.add_argument("output", type=Path)
    parser.add_argument("--structure-source", type=Path)
    args = parser.parse_args()
    package(args.command, args.managed, args.runtime, args.output, args.structure_source)
