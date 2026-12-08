"""Compare each native command against the issued section reader on the review documents."""
import hashlib
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile

HOST = "ae730907a652f2aa2eabd563a82c9a38e038b9d3"
TAG = "v0.1.1-pr.226.346.g0a658f91eff9"
ARCHIVE = "52225403dac10bdc180239ddd139fea5f1e82e6efff4ef2bf6fef929096b8a40"
CASES = [
    ("Library/notes/zhao2026cfmpincidence.md", "10.1", 0),
    ("Library/ContinuousObservables/mullerududec2012signedcoupling.md", "5.1", 0),
    ("Library/missing-review-source.md", "10.1", 2),
    ("Library/notes/zhao2026cfmpincidence.md", "99999.1", 3),
    ("Library/notes/zhao2026cfmpincidence.md", "10.99999", 4),
]


def main():
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        subprocess.run(["gh", "release", "download", TAG, "--repo",
                        "the-omega-institute/trureturing-tools", "--pattern",
                        "trureturing-tools.tar.gz", "--dir", work], check=True)
        archive = work / "trureturing-tools.tar.gz"
        assert hashlib.sha256(archive.read_bytes()).hexdigest() == ARCHIVE
        script = work / "section-context.sh"
        with tarfile.open(archive) as package:
            script.write_bytes(package.extractfile("tools/scripts/agent/section-context.sh").read())
        for name in {name for name, _, expected in CASES if expected != 2}:
            path = work / name
            path.parent.mkdir(parents=True, exist_ok=True)
            endpoint = f"repos/the-omega-institute/trureturing/contents/{name}?ref={HOST}"
            path.write_bytes(subprocess.check_output(["gh", "api", "-H", "Accept: application/vnd.github.raw+json", endpoint]))
        for name, theorem, expected in CASES:
            previous = subprocess.run(["bash", script, name, theorem], cwd=work, capture_output=True)
            selected = subprocess.run([binary, "section-context", name, theorem], cwd=work, capture_output=True)
            assert selected.returncode == previous.returncode == expected, (name, theorem, selected.stderr)
            assert (selected.stdout, selected.stderr) == (previous.stdout, previous.stderr), (name, theorem)
            print(name, theorem, expected, hashlib.sha256(selected.stdout).hexdigest(), hashlib.sha256(selected.stderr).hexdigest())


if __name__ == "__main__":
    main()
