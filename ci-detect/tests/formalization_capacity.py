"""Exercise the packaged directory preflight on current, staged and ignored paths."""
import re
import subprocess
import sys
import tempfile
from pathlib import Path


def main():
    binary = Path(sys.argv[1]).resolve()
    owner = Path(sys.argv[2]).read_text()
    match, = re.findall(r"^\s*internal const int DirectoryFileLimit = ([1-9][0-9]*);\s*$", owner, re.M)
    limit = int(match)
    assert binary.with_name("directory-admission-limit").read_text() == f"{limit}\n"
    with tempfile.TemporaryDirectory() as workspace:
        root = Path(workspace)
        subprocess.run(["git", "init", "-q", workspace], check=True)
        lean = Path("D5/Example")
        mirror = Path("Blueprint") / lean
        for directory in (lean, mirror):
            (root / directory / "Nested").mkdir(parents=True)
            (root / directory / "Nested/Child").touch()
        (root / ".gitignore").write_text("*.unlisted\n")
        (root / lean / "noise.unlisted").touch()
        (root / mirror / "One.md").touch()
        (root / lean / "Link").symlink_to("Nested/Child")

        def check(path, expected, counts=None):
            result = subprocess.run([binary, "formalization-capacity", str(path)],
                                    cwd=root, capture_output=True, text=True)
            assert result.returncode == expected, (path, expected, result)
            if counts is None:
                assert result.stderr.startswith("CAPACITY_INVALID "), result
            else:
                lean_count, mirror_count = counts
                assert result.stdout == f"limit {limit}\n{path} {lean_count}\nBlueprint/{path} {mirror_count}\n", result
                assert not result.stderr, result

        check(lean, 0, (0, 0))
        check(lean / "New", 0, (0, 0))
        (root / lean / "One.lean").touch()
        (root / mirror / "One.scribe.cs").touch()
        subprocess.run(["git", "add", "--", str(lean)], cwd=root, check=True)
        check(lean, 0, (1, 1))
        (root / lean / "One.lean").unlink()
        check(lean, 0, (0, 1))
        for i in range(1, limit):
            (root / lean / f"Module{i}.lean").touch()
        check(lean, 0, (limit - 1, 1))
        (root / lean / "AtLimit.lean").touch()
        check(lean, 1, (limit, 1))
        (root / lean / "OverLimit.lean").touch()
        check(lean, 1, (limit + 1, 1))
        (root / lean / "AtLimit.lean").unlink()
        (root / lean / "OverLimit.lean").unlink()
        for i in range(1, limit):
            (root / mirror / f"Module{i}.scribe.cs").touch()
        check(lean, 1, (limit - 1, limit))
        check(lean / "../Escape", 2)
        check(lean / "Link", 2)
        check(root / lean, 2)


if __name__ == "__main__":
    main()
