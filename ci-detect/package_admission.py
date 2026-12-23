"""Package the native admission command and its framework-dependent publish output."""
import argparse
import gzip
import hashlib
import json
import tarfile
from pathlib import Path


def package(command, managed, source, readers, runtime, output):
    files = {"trureturing-admission": command}
    for path in sorted(managed.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(managed)
        if relative.parts[0] == "runtimes" and relative.parts[1] != runtime:
            continue
        files["managed/" + relative.as_posix()] = path
    if any("managed/StrataLint." + suffix in files for suffix in ("dll", "deps.json", "runtimeconfig.json")):
        raise ValueError("unexpected legacy admission CLI")
    locator = "libnethost.dylib" if runtime == "osx-arm64" else "libnethost.so"
    for name in (locator, "nethost-notices/LICENSE.txt", "nethost-notices/ThirdPartyNotices.txt",
                 "tools-release-members", "trureturing-lean-deposit", "trureturing-engineering", "trureturing-ci-check",
                 "StrataLint.Scribe.deps.json", "StrataLint.Scribe.runtimeconfig.json", "Microsoft.CodeAnalysis.dll",
                 "StrataLint.Engine.dll", "StrataLint.Scribe.dll", "Microsoft.CodeAnalysis.CSharp.dll"):
        if "managed/" + name not in files:
            raise ValueError(f"missing published admission dependency: {name}")
    for logical in ("tools/StrataLint.Engine/RepositoryIo/RegisteredCheckMaterials.cs",
                    "tools/Trureturing.Truth/YamlSubsetParser.cs"):
        files["sources/" + logical] = readers / logical
    materials = {}
    for catalog in ("rule-build-materials.json", "historical-delta-sources.json"):
        materials.update(json.loads(Path(__file__).with_name(catalog).read_bytes()))
    for logical, material in materials.items():
        member = material["member"]
        original = source / logical
        published = files[member] if member.startswith("managed/Scripting/") else original
        for path in (original, published):
            if hashlib.sha256(path.read_bytes()).hexdigest() != material["sha256"]:
                raise ValueError(f"wrong registered rule build material: {path}")
        files[member] = published
    with output.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as archive:
            for name, path in files.items():
                member = tarfile.TarInfo(name)
                member.size = path.stat().st_size
                executable = name in ("trureturing-admission", "managed/tools-release-members", "managed/trureturing-lean-deposit",
                                      "managed/trureturing-ci-check")
                member.mode = 0o755 if executable else 0o644
                with path.open("rb") as contents:
                    archive.addfile(member, contents)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", type=Path)
    parser.add_argument("managed", type=Path)
    parser.add_argument("source", type=Path)
    parser.add_argument("readers", type=Path)
    parser.add_argument("runtime", choices=("linux-x64", "linux-arm64", "osx-arm64"))
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    package(args.command, args.managed, args.source, args.readers, args.runtime, args.output)
