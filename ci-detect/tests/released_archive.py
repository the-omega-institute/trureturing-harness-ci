"""Compare the released Admission binary with the paired Tools archives on this platform."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile

ADMISSION = "the-omega-institute/trureturing-harness-ci"
TOOLS = "the-omega-institute/trureturing-tools"
PLATFORMS = ("linux-aarch64", "linux-x86_64", "macos-aarch64")


def release_asset(repo, release, filename, directory, expected_digest):
    directory.mkdir(parents=True)
    # A release's targetCommitish may be a branch. Resolve the published tag itself.
    revision = subprocess.check_output(
        ["gh", "api", f"repos/{repo}/commits/{release['tag']}", "--jq", ".sha"],
        text=True,
    ).strip()
    assert revision == release["source"], (repo, release["tag"], revision)
    archive = directory / filename
    subprocess.run(
        ["gh", "release", "download", release["tag"], "--repo", repo,
         "--pattern", filename, "--output", archive],
        check=True,
    )
    with archive.open("rb") as stream:
        assert hashlib.file_digest(stream, "sha256").hexdigest() == expected_digest
    return archive


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=PLATFORMS)
    parser.add_argument("--inputs", default="paired-tools-230.json")
    options = parser.parse_args()
    platform = options.platform
    tests = Path(__file__).resolve().parent
    inputs = json.loads((tests / options.inputs).read_bytes())
    admission = inputs["admission"]
    filename = f"trureturing-admission-{platform}.tar.gz"
    digest = admission["assets"][filename]

    with tempfile.TemporaryDirectory(dir=os.environ.get("RUNNER_TEMP")) as temporary:
        root = Path(temporary)
        archive = release_asset(ADMISSION, admission, filename, root / "admission", digest)
        installed = root / "installed"
        installed.mkdir()
        with tarfile.open(archive) as package:
            package.extractall(installed, filter="data")

        originals = {}
        for number, tools in inputs["tools"].items():
            originals[number] = release_asset(
                TOOLS, tools, "trureturing-tools.tar.gz", root / number, tools["sha256"]
            )

        for number, tools in inputs["tools"].items():
            args = [
                sys.executable, "-I", "-B", tests / "protected_delta_archive.py",
                installed / "trureturing-admission", originals[number], tools["sha256"],
                "--members", str(tools["members"]), "--projects", str(tools["projects"]),
            ]
            if "project_catalog" in tools:
                args.extend(["--project-archive", originals[tools["project_catalog"]]])
            subprocess.run(args, check=True)
            result = {
                "platform": platform,
                "source": admission["source"],
                "asset": digest,
                "tools": number,
                "archive": tools["sha256"],
                "members": tools["members"],
                "projects": tools["projects"],
            }
            print("PAIRED_ADMISSION " + json.dumps(result), flush=True)


if __name__ == "__main__":
    main()
