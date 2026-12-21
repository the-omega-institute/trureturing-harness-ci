"""Build and package the scoped benchmark issuer from the selected source commit."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import tarfile

SOURCE = Path(__file__).resolve().parents[2]
COMMAND = "trureturing-benchmark-round"
PLATFORMS = {
    ("Linux", "x86_64"): "linux-x86_64",
    ("Linux", "aarch64"): "linux-aarch64",
    ("Darwin", "arm64"): "macos-aarch64",
}


def git(*args):
    return subprocess.check_output(["git", "-C", SOURCE, *args], text=True).strip()


def package(target, output):
    system = platform.system()
    expected_platform = PLATFORMS[(system, platform.machine())]
    if output.name != f"{COMMAND}-{expected_platform}.tar.gz":
        raise ValueError(f"archive name must identify {expected_platform}")
    commit = git("rev-parse", "HEAD")
    if git("status", "--porcelain", "--", "ci-detect"):
        raise ValueError("the issuer needs its committed source and a separate build directory")
    target.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), TRURETURING_BENCHMARK_SOURCE=commit)
    env.pop("TRURETURING_BENCHMARK_LAUNCHER_SHA", None)
    files = {}
    if system == "Linux":
        launcher = target / "release" / "cgroup-launch"
        subprocess.run(
            ["cargo", "build", "--locked", "--release", "--bin", "cgroup-launch"],
            cwd=SOURCE / "ci-detect", env=env, check=True,
        )
        env["TRURETURING_BENCHMARK_LAUNCHER_SHA"] = hashlib.sha256(launcher.read_bytes()).hexdigest()
        files["cgroup-launch"] = launcher
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "--bin", COMMAND],
        cwd=SOURCE / "ci-detect", env=env, check=True,
    )
    binary = target / "release" / COMMAND
    pin = json.loads(subprocess.check_output([binary, "identity"]))
    if pin != {"component": COMMAND, "source_sha": commit}:
        raise ValueError("installed issuer disagrees with package source")
    files[COMMAND] = binary
    with output.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mtime=0) as gzip_file:
        with tarfile.open(fileobj=gzip_file, mode="w") as archive:
            for name, path in sorted(files.items()):
                member = tarfile.TarInfo(name)
                member.size = path.stat().st_size
                member.mode = 0o755
                with path.open("rb") as contents:
                    archive.addfile(member, contents)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", type=Path)
    parser.add_argument("archive", type=Path)
    arguments = parser.parse_args()
    package(arguments.target.resolve(), arguments.archive.resolve())
