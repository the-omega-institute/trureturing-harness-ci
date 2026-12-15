"""Package the native selftest and the verified historical source inventories."""
import gzip
import sys
import tarfile
from pathlib import Path


def package(binary, installed, output):
    inputs = installed / "selftest-sources"
    inventories = sorted(inputs.glob("*/inventory.json"))
    if len(inventories) != 4:
        raise ValueError("expected four verified selftest inventories")
    files = {"trureturing-admission": binary}
    for path in sorted(inputs.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"unexpected inventory link: {path}")
        if path.is_file():
            files[path.relative_to(installed).as_posix()] = path
    with output.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as stream:
        with tarfile.open(fileobj=stream, mode="w") as archive:
            for name, path in files.items():
                member = tarfile.TarInfo(name)
                member.size = path.stat().st_size
                member.mode = 0o755 if path == binary else 0o644
                with path.open("rb") as contents:
                    archive.addfile(member, contents)


if __name__ == "__main__":
    package(*(Path(arg) for arg in sys.argv[1:]))
