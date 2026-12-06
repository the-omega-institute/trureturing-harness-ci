"""Package the native admission command and its framework-dependent publish output."""
import argparse
import gzip
import tarfile
from pathlib import Path


def package(command, managed, runtime, output):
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
    args = parser.parse_args()
    package(args.command, args.managed, args.runtime, args.output)
