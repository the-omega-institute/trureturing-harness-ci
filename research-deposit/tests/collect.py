"""Compare the terminal collector's report and refusal ordering in real Git worktrees."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


binary = Path(sys.argv[1]).resolve()
reference = os.environ.get("RESEARCH_COLLECT_ORIGINAL")
def git(tree, *arguments):
    return subprocess.check_output(["git", "-C", tree, *arguments], text=True).strip()


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    tree = root / "lane"
    tree.mkdir()
    git(tree, "init", "-q", "-b", "base")
    git(tree, "config", "user.name", "Lane operator")
    git(tree, "config", "user.email", "lane@example.invalid")
    (tree / "README").write_text("base\n")
    git(tree, "add", "README")
    git(tree, "commit", "-qm", "Base")
    git(tree, "update-ref", "refs/remotes/origin/dev", "HEAD")
    git(tree, "switch", "-qc", "collection")
    bucket = tree / "D5" / "Test"
    bucket.mkdir(parents=True)
    (bucket / "Atom.lean").write_text("-- example\n")
    (tree / "README").write_text("lane\n")
    git(tree, "add", "D5", "README")
    git(tree, "commit", "-qm", "New atom")
    linked = root / "registered"
    git(tree, "worktree", "add", "-q", "-b", "linked", linked)
    tool_dir = root / "bin"
    tool_dir.mkdir()
    gh = tool_dir / "gh"
    gh.write_text("#!/bin/sh\n" + 'test -z "${GH_TOKEN-}${GITHUB_TOKEN-}" || exit 1\n' +
                  'printf "%s\\n" "issue 42 merged"\n')
    gh.chmod(0o755)
    env = os.environ | {"TMPDIR": str(root), "PATH": str(tool_dir) + os.pathsep + os.environ["PATH"],
                        "GH_TOKEN": "test", "GITHUB_TOKEN": "test"}
    def case(args, code, expected, stderr=False):
        def run(command):
            return subprocess.run(command + list(map(str, args)), env=env, cwd=root, capture_output=True)
        actual = run([binary, "--collect-lane"])
        assert actual.returncode == code, (args, actual.returncode, actual.stderr)
        stream = (actual.stderr if stderr else actual.stdout).decode()
        assert all(part in stream for part in expected), (args, expected, stream)
        if reference:
            old = run(["bash", reference])
            assert (actual.returncode, actual.stdout, actual.stderr) == (old.returncode, old.stdout, old.stderr), (args, actual, old)
    case([], 64, ["COLLECT_USAGE"], True)
    case(["w72", linked], 65, ["COLLECT_NO_STATUS"], True)
    attempt = root / "consensus-rnd" / "sshx" / "w72" / "attempt-1"
    attempt.mkdir(parents=True)
    (attempt / "status.json").write_text(json.dumps({"status": "COMPLETE", "carrier_exit": 0}, indent=2))
    case(["w72", root], 66, ["COLLECT_BAD_WORKTREE"], True)
    case(["w72", linked], 0, ["sentinel=ABSENT", "=== envelope ABSENT", "D5/Test dev=0 +branch=1", "=== merge-tree\nclean", "issue 42 merged\nCOLLECT_OK"])
    (attempt / "completion.sentinel").touch()
    (attempt / "result.json").write_text(json.dumps({"conclusion":{"lane":"w72", "atoms":[
        {"atom_id":"A", "outcome":"ejected", "notes":"needs review", "known_source_defects":["δ"], "clause_matrix":[1,2]}]}}))
    case(["w72", tree, "1"], 0, ["sentinel=present", "needs review", "clause_matrix rows: 2", '[["δ"]]'])
    git(tree, "switch", "-q", "base")
    (tree / "README").write_text("dev\n")
    git(tree, "add", "README")
    git(tree, "commit", "-qm", "Conflicting change")
    git(tree, "update-ref", "refs/remotes/origin/dev", "HEAD")
    case(["w72", linked], 0, ["=== merge-tree\nCONFLICT", "COLLECT_OK"])
    case(["w72", linked, "2"], 65, ["attempt-2"], True)
